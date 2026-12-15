use crate::error::AppResult;
use std::fs::File;
use std::io::Write;
use std::path::Path;

const SECTOR_SIZE: usize = 2048;

pub struct CloudInitConfig<'a> {
    pub instance_id: &'a str,
    pub hostname: &'a str,
    pub username: &'a str,
    pub ssh_public_key: &'a str,
    pub password: Option<&'a str>,
    pub preinstall_docker: bool,
}

/// Generate Ubuntu NoCloud `user-data`, `meta-data`, and `network-config` payloads
/// and package them into a valid ISO 9660 + Rock Ridge (`NM`) seed image (`cidata.iso`)
/// purely in Rust — no external `mkisofs` or `genisoimage` binary required.
pub fn create_nocloud_seed_iso(out_path: &Path, cfg: &CloudInitConfig<'_>) -> AppResult<()> {
    let meta_data = format!(
        "instance-id: {}\nlocal-hostname: {}\n",
        cfg.instance_id, cfg.hostname
    );

    let mut user_data = String::new();
    user_data.push_str("#cloud-config\n");
    user_data.push_str(&format!("hostname: {}\n", cfg.hostname));
    user_data.push_str("manage_etc_hosts: true\n");
    user_data.push_str("package_update: false\n");
    user_data.push_str("package_upgrade: false\n");
    user_data.push_str("growpart:\n  mode: auto\n  devices: ['/']\n");
    user_data.push_str("resize_rootfs: true\n");
    user_data.push_str("users:\n");
    user_data.push_str(&format!("  - name: {}\n", cfg.username));
    user_data.push_str("    groups: [sudo, adm, dialout]\n");
    user_data.push_str("    shell: /bin/bash\n");
    user_data.push_str("    sudo: ALL=(ALL) NOPASSWD:ALL\n");
    user_data.push_str("    lock_passwd: false\n");
    user_data.push_str("    ssh_authorized_keys:\n");
    user_data.push_str(&format!("      - {}\n", cfg.ssh_public_key.trim()));
    // Dedicated unprivileged app runtime user (no sudo, no docker group, no interactive login)
    user_data.push_str("  - name: cloudlab-app\n");
    user_data.push_str("    system: true\n");
    user_data.push_str("    shell: /usr/sbin/nologin\n");
    user_data.push_str("    lock_passwd: true\n");

    if let Some(pwd) = cfg.password {
        if !pwd.is_empty() {
            // Escape YAML single quotes safely. Note: cidata.iso is auto-ejected & deleted after boot.
            let escaped = pwd.replace('\'', "''");
            user_data.push_str("ssh_pwauth: true\n");
            user_data.push_str("chpasswd:\n  expire: false\n  users:\n");
            user_data.push_str(&format!("    - name: {}\n", cfg.username));
            user_data.push_str(&format!("      password: '{}'\n", escaped));
            user_data.push_str("      type: text\n");
        } else {
            user_data.push_str("ssh_pwauth: false\n");
        }
    } else {
        user_data.push_str("ssh_pwauth: false\n");
    }

    // Bake public DNS, Docker NAT/log limits, and Host/LAN egress isolation into every new Droplet
    user_data.push_str("write_files:\n");
    user_data.push_str("  - path: /etc/systemd/resolved.conf.d/cloudlab-dns.conf\n");
    user_data.push_str("    permissions: '0644'\n");
    user_data.push_str("    content: |\n");
    user_data.push_str("      [Resolve]\n");
    user_data.push_str("      DNS=1.1.1.1 8.8.8.8\n");
    user_data.push_str("      FallbackDNS=9.9.9.9\n");
    user_data.push_str("  - path: /etc/docker/daemon.json\n");
    user_data.push_str("    permissions: '0644'\n");
    user_data.push_str("    content: |\n");
    user_data.push_str("      {\n");
    user_data.push_str("        \"log-driver\": \"json-file\",\n");
    user_data.push_str("        \"log-opts\": { \"max-size\": \"10m\", \"max-file\": \"3\" },\n");
    user_data.push_str("        \"max-concurrent-downloads\": 3,\n");
    user_data.push_str("        \"max-concurrent-uploads\": 2\n");
    user_data.push_str("      }\n");
    user_data.push_str("  - path: /usr/local/sbin/cloudlab-egress-isolation.sh\n");
    user_data.push_str("    permissions: '0755'\n");
    user_data.push_str("    content: |\n");
    user_data.push_str("      #!/usr/bin/env bash\n");
    user_data.push_str("      set -euo pipefail\n");
    user_data.push_str("      WAN_IF=$(ip -o -4 route show to default | awk '{print $5; exit}')\n");
    user_data.push_str("      [ -n \"$WAN_IF\" ] || WAN_IF=\"enp0s3\"\n");
    user_data.push_str("      iptables -N CLOUDLAB_EGRESS 2>/dev/null || iptables -F CLOUDLAB_EGRESS\n");
    user_data.push_str("      iptables -D OUTPUT -o \"$WAN_IF\" -j CLOUDLAB_EGRESS 2>/dev/null || true\n");
    user_data.push_str("      iptables -I OUTPUT 1 -o \"$WAN_IF\" -j CLOUDLAB_EGRESS\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 10.0.2.3/32 -p udp --dport 53 -j RETURN\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 10.0.2.3/32 -p tcp --dport 53 -j RETURN\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -p udp --dport 67:68 -j RETURN\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 10.0.2.2/32 -j DROP\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 10.0.0.0/8 -j DROP\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 172.16.0.0/12 -j DROP\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 192.168.0.0/16 -j DROP\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -d 169.254.0.0/16 -j DROP\n");
    user_data.push_str("      iptables -A CLOUDLAB_EGRESS -j RETURN\n");
    user_data.push_str("      if iptables -L DOCKER-USER >/dev/null 2>&1; then\n");
    user_data.push_str("        iptables -N CLOUDLAB_DOCKER_EGRESS 2>/dev/null || iptables -F CLOUDLAB_DOCKER_EGRESS\n");
    user_data.push_str("        iptables -D DOCKER-USER -o \"$WAN_IF\" -j CLOUDLAB_DOCKER_EGRESS 2>/dev/null || true\n");
    user_data.push_str("        iptables -I DOCKER-USER 1 -o \"$WAN_IF\" -j CLOUDLAB_DOCKER_EGRESS\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.2.3/32 -p udp --dport 53 -j RETURN\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.2.3/32 -p tcp --dport 53 -j RETURN\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.2.2/32 -j DROP\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.0.0/8 -j DROP\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 172.16.0.0/12 -j DROP\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 192.168.0.0/16 -j DROP\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -d 169.254.0.0/16 -j DROP\n");
    user_data.push_str("        iptables -A CLOUDLAB_DOCKER_EGRESS -j RETURN\n");
    user_data.push_str("      fi\n");
    user_data.push_str("  - path: /etc/systemd/system/cloudlab-egress-isolation.service\n");
    user_data.push_str("    permissions: '0644'\n");
    user_data.push_str("    content: |\n");
    user_data.push_str("      [Unit]\n");
    user_data.push_str("      Description=CloudLab Host & Private LAN Egress Isolation\n");
    user_data.push_str("      After=network-online.target docker.service\n");
    user_data.push_str("      Wants=network-online.target\n");
    user_data.push_str("      [Service]\n");
    user_data.push_str("      Type=oneshot\n");
    user_data.push_str("      RemainAfterExit=yes\n");
    user_data.push_str("      ExecStart=/usr/local/sbin/cloudlab-egress-isolation.sh\n");
    user_data.push_str("      [Install]\n");
    user_data.push_str("      WantedBy=multi-user.target\n");

    user_data.push_str("runcmd:\n");
    user_data.push_str("  - systemctl enable ssh || true\n");
    user_data.push_str("  - systemctl start ssh || true\n");
    user_data.push_str("  - systemctl restart systemd-resolved || true\n");
    user_data.push_str("  - systemctl daemon-reload || true\n");
    user_data.push_str("  - systemctl enable --now cloudlab-egress-isolation.service || true\n");
    user_data.push_str("  - ufw default deny incoming && ufw default allow outgoing && ufw allow 22/tcp && ufw allow 80/tcp && ufw allow 443/tcp && ufw --force enable || true\n");
    user_data.push_str("  - mkdir -p /var/log/cloudlab /opt/cloudlab/projects\n");
    if cfg.preinstall_docker {
        user_data.push_str("  - DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq docker.io docker-compose-v2 && systemctl enable --now docker && usermod -aG docker ");
        user_data.push_str(cfg.username);
        user_data.push_str(" || true\n");
    }
    user_data.push_str("  - touch /etc/cloudlab-ready\n");

    let network_config = "version: 2\nethernets:\n  default-nic:\n    match:\n      name: \"en*\"\n    dhcp4: true\n  fallback-eth:\n    match:\n      name: \"eth*\"\n    dhcp4: true\n";

    let files: Vec<(&str, &str, &[u8])> = vec![
        ("META_DAT.;1", "meta-data", meta_data.as_bytes()),
        ("USER_DAT.;1", "user-data", user_data.as_bytes()),
        ("NET_CONF.;1", "network-config", network_config.as_bytes()),
    ];

    let iso_bytes = build_iso9660_nocloud("cidata", &files);
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut f = File::create(out_path)?;
    f.write_all(&iso_bytes)?;
    f.flush()?;
    Ok(())
}

fn write_both_u16(buf: &mut [u8], offset: usize, val: u16) {
    buf[offset..offset + 2].copy_from_slice(&val.to_le_bytes());
    buf[offset + 2..offset + 4].copy_from_slice(&val.to_be_bytes());
}

fn write_both_u32(buf: &mut [u8], offset: usize, val: u32) {
    buf[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
    buf[offset + 4..offset + 8].copy_from_slice(&val.to_be_bytes());
}

fn build_dir_record(
    lba: u32,
    size: u32,
    is_dir: bool,
    iso_ident: &[u8],
    rock_ridge_name: Option<&str>,
    is_root_self: bool,
) -> Vec<u8> {
    let mut rec = vec![0u8; 33];
    write_both_u32(&mut rec, 2, lba);
    write_both_u32(&mut rec, 10, size);
    // Date/time: 2026-01-01 00:00:00 UTC
    rec[18] = 126; // years since 1900
    rec[19] = 1;
    rec[20] = 1;
    rec[21] = 0;
    rec[22] = 0;
    rec[23] = 0;
    rec[24] = 0;
    rec[25] = if is_dir { 0x02 } else { 0x00 };
    rec[26] = 0;
    rec[27] = 0;
    write_both_u16(&mut rec, 28, 1);
    rec[32] = iso_ident.len() as u8;
    rec.extend_from_slice(iso_ident);
    if iso_ident.len() % 2 == 0 {
        rec.push(0);
    }

    // System Use (SUSP + Rock Ridge) so Linux ISO9660 driver exposes exact lowercase filenames.
    if is_root_self {
        // SP (SUSP indicator)
        rec.extend_from_slice(&[b'S', b'P', 7, 1, 0xBE, 0xEF, 0]);
        // ER (Rock Ridge RRIP_1991A identifier)
        let id = b"RRIP_1991A";
        let desc = b"THE ROCK RIDGE INTERCHANGE PROTOCOL PROVIDES SUPPORT FOR POSIX FILE SYSTEM SEMANTICS";
        let src = b"PLEASE CONTACT DISC PUBLISHER FOR SPECIFICATION SOURCE.";
        let er_len = (8 + id.len() + desc.len() + src.len()) as u8;
        rec.extend_from_slice(&[b'E', b'R', er_len, 1, id.len() as u8, desc.len() as u8, src.len() as u8, 1]);
        rec.extend_from_slice(id);
        rec.extend_from_slice(desc);
        rec.extend_from_slice(src);
    }

    if let Some(rr_name) = rock_ridge_name {
        let name_bytes = rr_name.as_bytes();
        let nm_len = (5 + name_bytes.len()) as u8;
        rec.extend_from_slice(&[b'N', b'M', nm_len, 1, 0]);
        rec.extend_from_slice(name_bytes);
    }

    if rec.len() % 2 != 0 {
        rec.push(0);
    }
    rec[0] = rec.len() as u8;
    rec
}

fn build_iso9660_nocloud(volume_id: &str, files: &[(&str, &str, &[u8])]) -> Vec<u8> {
    // Sector layout:
    // 0..15  : System Area (zeros)
    // 16     : Primary Volume Descriptor
    // 17     : Volume Descriptor Set Terminator
    // 18     : L-Type Path Table
    // 19     : M-Type Path Table
    // 20     : Root Directory
    // 21+    : File data extents
    let root_lba: u32 = 20;
    let mut next_lba: u32 = 21;

    let mut file_extents: Vec<(u32, u32)> = Vec::new();
    for (_, _, data) in files {
        let sectors = ((data.len() + SECTOR_SIZE - 1) / SECTOR_SIZE).max(1) as u32;
        file_extents.push((next_lba, data.len() as u32));
        next_lba += sectors;
    }
    let total_sectors = next_lba;

    let mut root_dir = Vec::new();
    root_dir.extend_from_slice(&build_dir_record(
        root_lba,
        SECTOR_SIZE as u32,
        true,
        &[0x00],
        None,
        true,
    ));
    root_dir.extend_from_slice(&build_dir_record(
        root_lba,
        SECTOR_SIZE as u32,
        true,
        &[0x01],
        None,
        false,
    ));
    for (idx, (iso_name, rr_name, _)) in files.iter().enumerate() {
        let (lba, size) = file_extents[idx];
        root_dir.extend_from_slice(&build_dir_record(
            lba,
            size,
            false,
            iso_name.as_bytes(),
            Some(rr_name),
            false,
        ));
    }
    let root_dir_len = SECTOR_SIZE as u32;
    root_dir.resize(SECTOR_SIZE, 0);

    let mut image = vec![0u8; (total_sectors as usize) * SECTOR_SIZE];

    // Sector 16: Primary Volume Descriptor
    let pvd = &mut image[16 * SECTOR_SIZE..17 * SECTOR_SIZE];
    pvd[0] = 1; // Primary Volume Descriptor
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[6] = 1; // Version
    // System Identifier (bytes 8..40)
    pvd[8..40].fill(b' ');
    pvd[8..16].copy_from_slice(b"CLOUDLAB");
    // Volume Identifier (bytes 40..72) — must be "cidata" for cloud-init NoCloud!
    pvd[40..72].fill(b' ');
    let vid = volume_id.as_bytes();
    let vid_len = vid.len().min(32);
    pvd[40..40 + vid_len].copy_from_slice(&vid[..vid_len]);
    // Volume Space Size
    write_both_u32(pvd, 80, total_sectors);
    // Volume Set Size & Sequence Number
    write_both_u16(pvd, 120, 1);
    write_both_u16(pvd, 124, 1);
    // Logical Block Size
    write_both_u16(pvd, 128, SECTOR_SIZE as u16);
    // Path Table Size (10 bytes for single root entry)
    write_both_u32(pvd, 132, 10);
    // L-Path Table LBA (little-endian)
    pvd[140..144].copy_from_slice(&18u32.to_le_bytes());
    // M-Path Table LBA (big-endian)
    pvd[148..152].copy_from_slice(&19u32.to_be_bytes());
    // Root Directory Record in PVD (bytes 156..190, 34 bytes)
    let pvd_root_rec = build_dir_record(root_lba, root_dir_len, true, &[0x00], None, false);
    pvd[156..156 + pvd_root_rec.len()].copy_from_slice(&pvd_root_rec);
    // Fill string fields with spaces
    pvd[190..813].fill(b' ');
    pvd[881] = 1; // File Structure Version

    // Sector 17: Volume Descriptor Set Terminator
    let term = &mut image[17 * SECTOR_SIZE..18 * SECTOR_SIZE];
    term[0] = 255;
    term[1..6].copy_from_slice(b"CD001");
    term[6] = 1;

    // Sector 18: L-Type Path Table
    let lpt = &mut image[18 * SECTOR_SIZE..19 * SECTOR_SIZE];
    lpt[0] = 1; // length of directory identifier
    lpt[1] = 0; // extended attribute length
    lpt[2..6].copy_from_slice(&root_lba.to_le_bytes());
    lpt[6..8].copy_from_slice(&1u16.to_le_bytes());
    lpt[8] = 0; // root ident
    lpt[9] = 0; // padding

    // Sector 19: M-Type Path Table
    let mpt = &mut image[19 * SECTOR_SIZE..20 * SECTOR_SIZE];
    mpt[0] = 1;
    mpt[1] = 0;
    mpt[2..6].copy_from_slice(&root_lba.to_be_bytes());
    mpt[6..8].copy_from_slice(&1u16.to_be_bytes());
    mpt[8] = 0;
    mpt[9] = 0;

    // Sector 20: Root Directory
    image[20 * SECTOR_SIZE..21 * SECTOR_SIZE].copy_from_slice(&root_dir);

    // Sectors 21+: File contents
    for (idx, (_, _, data)) in files.iter().enumerate() {
        let (lba, _) = file_extents[idx];
        let start = (lba as usize) * SECTOR_SIZE;
        image[start..start + data.len()].copy_from_slice(data);
    }

    image
}
