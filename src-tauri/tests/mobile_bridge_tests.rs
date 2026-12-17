use base64::Engine as _;
use cloudlab_lib::ai::AiCoordinator;
use cloudlab_lib::ai_tools::ToolContext;
use cloudlab_lib::db::Database;
use cloudlab_lib::fullstack_deploy::DeploymentCoordinator;
use cloudlab_lib::keys;
use cloudlab_lib::mobile_bridge::{
    canonical_signing_payload, compute_sas_code, ensure_desktop_identity_key, get_mobile_config,
    save_mobile_config, sign_p256_message, verify_p256_signature, MobileBridgeManager,
};
use cloudlab_lib::models::{DropletStatus, MobileBridgeConfig, PairedMobileDevice};
use cloudlab_lib::monitor::MonitorCollector;
use cloudlab_lib::provisioner::{self, ProvisionCoordinator};
use cloudlab_lib::updater::OtaUpdaterManager;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{DerSignature, SigningKey};
use p256::pkcs8::EncodePublicKey;
use rand::rngs::OsRng;
use serde_json::{json, Value};
use uuid::Uuid;

fn temp_db() -> (Database, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("cloudlab-mobile-test-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    let db_path = dir.join("test.db");
    let db = Database::open(&db_path).expect("open temp sqlite db");
    (db, dir)
}

fn desktop_identity_key_dpapi_persistence_roundtrip() {
    let (db, dir) = temp_db();
    let (sk1, spki1) = ensure_desktop_identity_key(&db).expect("generate desktop key");
    assert!(!spki1.is_empty());

    // Second call must reload the exact same persisted DPAPI keypair
    let (_sk2, spki2) = ensure_desktop_identity_key(&db).expect("reload desktop key");
    assert_eq!(spki1, spki2, "Desktop P-256 identity key must be persistent");

    // Sign and verify with loaded key
    let msg = b"cloudlab-identity-check";
    let sig = sign_p256_message(&sk1, msg);
    assert!(verify_p256_signature(&spki2, msg, &sig));

    let _ = std::fs::remove_dir_all(&dir);
}

fn ecdsa_p256_p1363_and_der_verification_and_tamper_rejection() {
    let mobile_sk = SigningKey::random(&mut OsRng);
    let spki_der = mobile_sk
        .verifying_key()
        .to_public_key_der()
        .expect("export SPKI");
    let mobile_spki_b64 = base64::engine::general_purpose::STANDARD.encode(spki_der.as_bytes());

    let other_sk = SigningKey::random(&mut OsRng);
    let other_spki_b64 = base64::engine::general_purpose::STANDARD.encode(
        other_sk
            .verifying_key()
            .to_public_key_der()
            .expect("export other SPKI")
            .as_bytes(),
    );

    let body = br#"{"action":"pause_all"}"#;
    let payload = canonical_signing_payload(
        "POST",
        "/api/m/tunnels/toggle",
        "1799000000000",
        "nonce-abc-123",
        body,
    );

    // 1. IEEE P1363 64-byte signature (WebCrypto / @noble/curves format)
    let p1363_sig = sign_p256_message(&mobile_sk, &payload);
    assert!(
        verify_p256_signature(&mobile_spki_b64, &payload, &p1363_sig),
        "Valid P1363 signature must verify"
    );

    // 2. ASN.1 DER signature (native iOS CryptoKit / Android Keystore format)
    let der_sig: DerSignature = mobile_sk.sign(&payload);
    let der_sig_b64 = base64::engine::general_purpose::STANDARD.encode(der_sig.as_bytes());
    assert!(
        verify_p256_signature(&mobile_spki_b64, &payload, &der_sig_b64),
        "Valid ASN.1 DER signature must verify"
    );

    // 3. Tamper detection across every canonical field
    let tampered_method = canonical_signing_payload(
        "DELETE",
        "/api/m/tunnels/toggle",
        "1799000000000",
        "nonce-abc-123",
        body,
    );
    assert!(!verify_p256_signature(&mobile_spki_b64, &tampered_method, &p1363_sig));

    let tampered_path = canonical_signing_payload(
        "POST",
        "/api/m/droplets/1/power",
        "1799000000000",
        "nonce-abc-123",
        body,
    );
    assert!(!verify_p256_signature(&mobile_spki_b64, &tampered_path, &p1363_sig));

    let tampered_ts = canonical_signing_payload(
        "POST",
        "/api/m/tunnels/toggle",
        "1799000000001",
        "nonce-abc-123",
        body,
    );
    assert!(!verify_p256_signature(&mobile_spki_b64, &tampered_ts, &p1363_sig));

    let tampered_nonce = canonical_signing_payload(
        "POST",
        "/api/m/tunnels/toggle",
        "1799000000000",
        "nonce-abc-124",
        body,
    );
    assert!(!verify_p256_signature(&mobile_spki_b64, &tampered_nonce, &p1363_sig));

    let tampered_body = canonical_signing_payload(
        "POST",
        "/api/m/tunnels/toggle",
        "1799000000000",
        "nonce-abc-123",
        br#"{"action":"resume_all"}"#,
    );
    assert!(!verify_p256_signature(&mobile_spki_b64, &tampered_body, &p1363_sig));

    // 4. Wrong public key must fail
    assert!(!verify_p256_signature(&other_spki_b64, &payload, &p1363_sig));
    assert!(!verify_p256_signature("not-base64!!!", &payload, &p1363_sig));
}

fn sas_code_determinism_and_mitm_detection() {
    let sas1 = compute_sas_code("DESKTOP_PUB_A", "MOBILE_PUB_B", "TOKEN_123");
    let sas2 = compute_sas_code("DESKTOP_PUB_A", "MOBILE_PUB_B", "TOKEN_123");
    assert_eq!(sas1, sas2, "SAS code must be deterministic");
    assert_eq!(sas1.len(), 7, "SAS format must be XXX-XXX");
    assert_eq!(&sas1[3..4], "-");
    assert!(sas1[0..3].chars().all(|c| c.is_ascii_digit()));
    assert!(sas1[4..7].chars().all(|c| c.is_ascii_digit()));

    // MITM altering any input must change the SAS verification code
    let sas_mitm_desktop = compute_sas_code("ATTACKER_PUB", "MOBILE_PUB_B", "TOKEN_123");
    let sas_mitm_mobile = compute_sas_code("DESKTOP_PUB_A", "ATTACKER_PUB", "TOKEN_123");
    let sas_mitm_token = compute_sas_code("DESKTOP_PUB_A", "MOBILE_PUB_B", "TOKEN_999");
    assert_ne!(sas1, sas_mitm_desktop);
    assert_ne!(sas1, sas_mitm_mobile);
    assert_ne!(sas1, sas_mitm_token);
}

fn paired_mobile_device_crud_scopes_and_revocation() {
    let (db, dir) = temp_db();
    let dev = PairedMobileDevice {
        id: "dev-iphone-1".into(),
        name: "iPhone 16 Pro".into(),
        platform: "ios".into(),
        public_key_spki: "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEtest".into(),
        scope: "operator".into(),
        allow_ssh: false,
        allow_destructive: false,
        last_ip: Some("192.168.1.42".into()),
        last_seen_at: Some("2026-12-16T10:00:00Z".into()),
        created_at: "2026-12-16T10:00:00Z".into(),
    };
    db.upsert_paired_mobile_device(&dev).expect("upsert paired device");

    let list = db.list_paired_mobile_devices().expect("list paired devices");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "iPhone 16 Pro");
    assert_eq!(list[0].scope, "operator");
    assert!(!list[0].allow_ssh);

    // Upgrade permissions dynamically from Desktop
    db.update_mobile_device_permissions("dev-iphone-1", "admin", true, true)
        .expect("update permissions");
    let updated = db
        .get_paired_mobile_device("dev-iphone-1")
        .expect("get device")
        .expect("device exists");
    assert_eq!(updated.scope, "admin");
    assert!(updated.allow_ssh);
    assert!(updated.allow_destructive);

    // Touch last seen
    db.touch_mobile_device_seen("dev-iphone-1", "100.88.12.5")
        .expect("touch seen");
    let touched = db
        .get_paired_mobile_device("dev-iphone-1")
        .expect("get device")
        .expect("device exists");
    assert_eq!(touched.last_ip.as_deref(), Some("100.88.12.5"));

    // 1-click revoke
    db.delete_paired_mobile_device("dev-iphone-1")
        .expect("revoke device");
    assert!(db
        .get_paired_mobile_device("dev-iphone-1")
        .expect("get revoked")
        .is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

fn mobile_bridge_config_validation_rules() {
    let (db, dir) = temp_db();

    // Default MUST be OFF for security
    let default_cfg = get_mobile_config(&db).expect("load default config");
    assert!(!default_cfg.enabled, "Mobile Companion Bridge must be OFF by default");
    assert_eq!(default_cfg.port, 9443);

    // Privileged port rejected
    let bad_port = MobileBridgeConfig {
        port: 80,
        ..default_cfg.clone()
    };
    assert!(save_mobile_config(&db, &bad_port).is_err());

    // Plain HTTP custom public URL rejected (must be HTTPS)
    let bad_custom = MobileBridgeConfig {
        custom_public_url: "http://companion.example.com".into(),
        ..default_cfg.clone()
    };
    assert!(save_mobile_config(&db, &bad_custom).is_err());

    // Plain WS relay URL rejected (must be WSS)
    let bad_relay = MobileBridgeConfig {
        relay_url: "ws://relay.example.com".into(),
        ..default_cfg.clone()
    };
    assert!(save_mobile_config(&db, &bad_relay).is_err());

    // Valid secure config accepted and persisted
    let valid_cfg = MobileBridgeConfig {
        enabled: true,
        port: 9555,
        bind_lan: true,
        custom_public_url: "https://companion.example.com/".into(),
        relay_url: "wss://cloudlab-mobile-relay.example.workers.dev/".into(),
        desktop_id: default_cfg.desktop_id.clone(),
        desktop_name: "Workstation-Alpha".into(),
    };
    let saved = save_mobile_config(&db, &valid_cfg).expect("save valid config");
    assert!(saved.enabled);
    assert_eq!(saved.port, 9555);
    assert_eq!(saved.custom_public_url, "https://companion.example.com");
    assert_eq!(saved.relay_url, "wss://cloudlab-mobile-relay.example.workers.dev");

    let reloaded = get_mobile_config(&db).expect("reload config");
    assert_eq!(reloaded.desktop_name, "Workstation-Alpha");
    assert!(reloaded.enabled);

    let _ = std::fs::remove_dir_all(&dir);
}

fn live_bridge_pairing_p256_auth_and_anti_replay_e2e() {
    let (db, dir) = temp_db();
    let mgr = MobileBridgeManager::new();

    // 1. Stopped bridge MUST refuse pairing QR generation
    assert!(
        mgr.create_pairing_session(&db, "operator", false, false).is_err(),
        "Stopped bridge must refuse pairing QR generation"
    );

    // Pick a loopback-only ephemeral test port
    let base_cfg = get_mobile_config(&db).expect("load default config");
    let test_port: u16 = 19443;
    let cfg = MobileBridgeConfig {
        enabled: true,
        port: test_port,
        bind_lan: false,
        custom_public_url: String::new(),
        relay_url: String::new(),
        desktop_id: base_cfg.desktop_id.clone(),
        desktop_name: "Test-Workstation".into(),
    };
    save_mobile_config(&db, &cfg).expect("save test config");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");

    rt.block_on(async {
        let ctx = ToolContext {
            app: None,
            db: db.clone(),
            provisioner: ProvisionCoordinator::new(),
            deployer: DeploymentCoordinator::new(),
            monitor: MonitorCollector::new(),
            updater: OtaUpdaterManager::new(false),
        };
        let status = mgr
            .start(ctx, AiCoordinator::new())
            .await
            .expect("start live mobile bridge");
        assert!(status.running);
        assert_eq!(status.port, test_port);

        let base_url = format!("http://127.0.0.1:{}", test_port);
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("reqwest client");

        // 2. Embedded PWA HTML & health check
        let pwa_html = client
            .get(format!("{}/", base_url))
            .send()
            .await
            .expect("GET /")
            .text()
            .await
            .expect("PWA html body");
        assert!(pwa_html.contains("CloudLab"), "Root route must serve embedded Mobile PWA");

        let health: Value = client
            .get(format!("{}/api/health", base_url))
            .send()
            .await
            .expect("GET /api/health")
            .json()
            .await
            .expect("health json");
        assert_eq!(health["ok"], json!(true));
        let desktop_pub = health["desktopPublicKeySpki"]
            .as_str()
            .expect("desktop public key")
            .to_string();
        assert!(!desktop_pub.is_empty());

        // 2b. Capacitor native WebView origins receive strict CORS preflight approval; third-party origins do NOT
        let cors_ok = client
            .request(reqwest::Method::OPTIONS, format!("{}/api/m/overview", base_url))
            .header("origin", "capacitor://localhost")
            .send()
            .await
            .expect("CORS OPTIONS capacitor://localhost");
        assert_eq!(cors_ok.status().as_u16(), 204);
        assert_eq!(
            cors_ok.headers().get("access-control-allow-origin").and_then(|v| v.to_str().ok()),
            Some("capacitor://localhost")
        );

        let cors_android = client
            .request(reqwest::Method::OPTIONS, format!("{}/api/m/overview", base_url))
            .header("origin", "http://localhost")
            .send()
            .await
            .expect("CORS OPTIONS http://localhost");
        assert_eq!(cors_android.status().as_u16(), 204);
        assert_eq!(
            cors_android.headers().get("access-control-allow-origin").and_then(|v| v.to_str().ok()),
            Some("http://localhost")
        );

        let cors_evil = client
            .get(format!("{}/api/health", base_url))
            .header("origin", "https://evil.example.com")
            .send()
            .await
            .expect("CORS GET evil origin");
        assert!(
            cors_evil.headers().get("access-control-allow-origin").is_none(),
            "Third-party web origins must NEVER receive CORS allow headers"
        );

        // 3. Unauthenticated request MUST be rejected with 401
        let unauth_resp = client
            .get(format!("{}/api/m/overview", base_url))
            .send()
            .await
            .expect("unauth GET /api/m/overview");
        assert_eq!(unauth_resp.status().as_u16(), 401);

        // 4. Generate ultra-short QR pairing session (`/?p=<22-char 128-bit token>`) and resolve via `/api/pair/info/{token}`
        let sess = mgr
            .create_pairing_session(&db, "operator", false, false)
            .expect("create pairing session");
        assert_eq!(sess.scope, "operator");
        assert!(sess.pairing_url.contains("/?p="), "QR URL must use ultra-short /?p= format");
        assert!(
            sess.pairing_url.len() < 75,
            "QR URL must stay compact (<75 chars) for instant phone camera scanning, got {} chars: {}",
            sess.pairing_url.len(),
            sess.pairing_url
        );
        let token_part = sess
            .pairing_url
            .split("/?p=")
            .nth(1)
            .expect("short pairing token param")
            .to_string();
        assert_eq!(token_part.len(), 22, "128-bit base64url token must be 22 chars");

        // Wrong token on /api/pair/info MUST fail with 401
        let bad_info = client
            .get(format!("{}/api/pair/info/invalid-token-value", base_url))
            .send()
            .await
            .expect("GET /api/pair/info invalid");
        assert_eq!(bad_info.status().as_u16(), 401);

        // Valid token on /api/pair/info returns desktop public key & session info
        let pair_json: Value = client
            .get(format!("{}/api/pair/info/{}", base_url, token_part))
            .send()
            .await
            .expect("GET /api/pair/info valid")
            .json()
            .await
            .expect("parse pair info json");
        assert_eq!(pair_json["s"], json!(sess.session_id));
        assert_eq!(pair_json["k"], json!(desktop_pub));

        // Approving before phone submits its public key must fail
        assert!(mgr.resolve_pairing_session(&db, &sess.session_id, true).is_err());

        // 5. Simulate phone submitting cryptographic P-256 pairing request
        let phone_sk = SigningKey::random(&mut OsRng);
        let phone_spki = base64::engine::general_purpose::STANDARD.encode(
            phone_sk
                .verifying_key()
                .to_public_key_der()
                .expect("phone spki")
                .as_bytes(),
        );
        let pair_msg = format!("pair:{}:{}:Pixel 9 Pro", sess.session_id, token_part);
        let pair_sig = sign_p256_message(&phone_sk, pair_msg.as_bytes());

        let pair_resp: Value = client
            .post(format!("{}/api/pair/request", base_url))
            .json(&json!({
                "sessionId": sess.session_id,
                "token": token_part,
                "deviceName": "Pixel 9 Pro",
                "platform": "android",
                "mobilePubKeySpki": phone_spki,
                "signature": pair_sig
            }))
            .send()
            .await
            .expect("POST /api/pair/request")
            .json()
            .await
            .expect("pair response json");

        let expected_sas = compute_sas_code(&desktop_pub, &phone_spki, &token_part);
        assert_eq!(pair_resp["status"], json!("pending_approval"));
        assert_eq!(pair_resp["sasCode"], json!(expected_sas));

        // 6. Desktop confirms 6-digit SAS and approves device
        let paired_dev = mgr
            .resolve_pairing_session(&db, &sess.session_id, true)
            .expect("approve pairing")
            .expect("paired device returned");
        assert_eq!(paired_dev.name, "Pixel 9 Pro");

        // 7. Phone makes real ECDSA P-256 signed GET /api/m/overview
        let ts = chrono::Utc::now().timestamp_millis().to_string();
        let nonce = Uuid::new_v4().to_string();
        let canonical = canonical_signing_payload("GET", "/api/m/overview", &ts, &nonce, &[]);
        let req_sig = sign_p256_message(&phone_sk, &canonical);

        let authed_resp = client
            .get(format!("{}/api/m/overview", base_url))
            .header("x-cloudlab-device", &paired_dev.id)
            .header("x-cloudlab-timestamp", &ts)
            .header("x-cloudlab-nonce", &nonce)
            .header("x-cloudlab-signature", &req_sig)
            .send()
            .await
            .expect("signed GET /api/m/overview");
        assert_eq!(authed_resp.status().as_u16(), 200);
        let overview: Value = authed_resp.json().await.expect("overview json");
        assert_eq!(overview["device"]["name"], json!("Pixel 9 Pro"));
        assert_eq!(overview["device"]["scope"], json!("operator"));

        // 8. Replaying the exact same signed request (same nonce) MUST be rejected with 401
        let replay_resp = client
            .get(format!("{}/api/m/overview", base_url))
            .header("x-cloudlab-device", &paired_dev.id)
            .header("x-cloudlab-timestamp", &ts)
            .header("x-cloudlab-nonce", &nonce)
            .header("x-cloudlab-signature", &req_sig)
            .send()
            .await
            .expect("replayed GET /api/m/overview");
        assert_eq!(
            replay_resp.status().as_u16(),
            401,
            "Replayed nonce must be rejected immediately"
        );

        // 9. Revoking the device from Desktop immediately invalidates fresh signed requests
        db.delete_paired_mobile_device(&paired_dev.id)
            .expect("revoke phone");
        let ts2 = chrono::Utc::now().timestamp_millis().to_string();
        let nonce2 = Uuid::new_v4().to_string();
        let canonical2 = canonical_signing_payload("GET", "/api/m/overview", &ts2, &nonce2, &[]);
        let req_sig2 = sign_p256_message(&phone_sk, &canonical2);

        let revoked_resp = client
            .get(format!("{}/api/m/overview", base_url))
            .header("x-cloudlab-device", &paired_dev.id)
            .header("x-cloudlab-timestamp", &ts2)
            .header("x-cloudlab-nonce", &nonce2)
            .header("x-cloudlab-signature", &req_sig2)
            .send()
            .await
            .expect("revoked GET /api/m/overview");
        assert_eq!(
            revoked_resp.status().as_u16(),
            401,
            "Revoked device must be rejected immediately"
        );

        mgr.stop().await;
    });

    let _ = std::fs::remove_dir_all(&dir);
}

fn provision_coordinator_tracks_active_and_transient_states() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    rt.block_on(async {
        let coord = ProvisionCoordinator::new();
        assert!(!coord.is_active("drop-1").await);
        let rx = coord.register("drop-1").await;
        assert!(coord.is_active("drop-1").await);
        assert!(!*rx.borrow());
        assert!(coord.cancel("drop-1").await);
        assert!(*rx.borrow());
        coord.finish("drop-1").await;
        assert!(!coord.is_active("drop-1").await);
        assert!(!coord.cancel("drop-1").await);
    });

    assert!(provisioner::is_transient_status(&DropletStatus::Booting));
    assert!(provisioner::is_transient_status(&DropletStatus::WaitingForSsh));
    assert!(provisioner::is_transient_status(&DropletStatus::Provisioning));
    assert!(provisioner::is_transient_status(&DropletStatus::Rebooting));
    assert!(!provisioner::is_transient_status(&DropletStatus::Running));
    assert!(!provisioner::is_transient_status(&DropletStatus::Stopped));
    assert!(!provisioner::is_transient_status(&DropletStatus::Error));
}

fn ssh_key_auto_dedup_and_log_activity_non_deadlock() {
    let (db, dir) = temp_db();

    // 1. Auto-deduplicating SSH key names prevents UNIQUE constraint failed: ssh_keys.name
    let name1 = keys::ensure_unique_ssh_key_name(&db, "ubuntu-web-01-key");
    assert_eq!(name1, "ubuntu-web-01-key");
    let k1 = keys::generate_managed_ssh_key(&db, &name1).expect("first key");
    assert_eq!(k1.name, "ubuntu-web-01-key");

    let name2 = keys::ensure_unique_ssh_key_name(&db, "ubuntu-web-01-key");
    assert_eq!(name2, "ubuntu-web-01-key-2");
    let k2 = keys::generate_managed_ssh_key(&db, &name2).expect("second deduplicated key");
    assert_eq!(k2.name, "ubuntu-web-01-key-2");

    // 2. Explicit duplicate key name returns friendly Validation error (not raw SQLite UNIQUE panic)
    assert!(keys::generate_managed_ssh_key(&db, "ubuntu-web-01-key").is_err());

    // 3. Logging activity and immediately querying settings must NEVER deadlock the SQLite Mutex
    for i in 0..5 {
        db.log_activity(
            None,
            Some("test-vm"),
            "vm_started",
            "info",
            &format!("Started test-vm #{}", i),
            None,
        )
        .expect("log_activity should never deadlock");
        let _ = db.get_settings().expect("get_settings right after log_activity");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

fn subq_provider_temperature_and_stage_app_tool_schema() {
    use cloudlab_lib::ai::model_disallows_custom_temperature;
    use cloudlab_lib::ai_tools;
    use cloudlab_lib::validation;

    // 1. SubQ AI is a first-class host-pinned official provider
    assert_eq!(validation::validate_ai_provider("subq").unwrap(), "subq");
    assert_eq!(
        validation::canonical_ai_endpoint("subq"),
        Some("https://api.subq.ai/v1")
    );
    assert_eq!(
        validation::validate_ai_endpoint("subq", "http://evil.example.com").unwrap(),
        ""
    );

    // 2. Fixed-temperature reasoning models omit custom `temperature`
    assert!(model_disallows_custom_temperature("subq", "https://api.subq.ai/v1", "subq-savant-1.4"));
    assert!(model_disallows_custom_temperature("openai_compatible", "https://api.subq.ai/v1", "subq-savant-latest"));
    assert!(model_disallows_custom_temperature("openai", "https://api.openai.com/v1", "o4-mini"));
    assert!(model_disallows_custom_temperature("openai", "https://api.openai.com/v1", "gpt-5"));
    assert!(!model_disallows_custom_temperature("openai", "https://api.openai.com/v1", "gpt-4.1-mini"));
    assert!(!model_disallows_custom_temperature("openai_compatible", "https://api.deepseek.com/v1", "deepseek-chat"));

    // 3. deploy_or_stage_project schema exposes folder/zip + VM sizing parameters
    let specs = ai_tools::all_tool_specs();
    let deploy_spec = specs
        .iter()
        .find(|s| s.name == "deploy_or_stage_project")
        .expect("deploy_or_stage_project tool exists");
    let props = deploy_spec.parameters["properties"].as_object().expect("properties object");
    assert!(props.contains_key("projectPath"));
    assert!(props.contains_key("sourceType"));
    assert!(props.contains_key("envFilePath"));
    assert!(props.contains_key("vcpus"));
    assert!(props.contains_key("ramMb"));
    assert!(props.contains_key("diskGb"));
}

fn ai_anti_hallucination_guardrail_and_history_sanitizer() {
    use cloudlab_lib::ai::{
        looks_like_hallucinated_tool_execution, strip_synthetic_action_lines,
    };

    let fake_reply = "On it. Checking project...\n\n[action `preview_local_project` (folder: D:\\Apps\\Test) -> executed: 18 files]\n\n[action `create_droplet` (Create Droplet 'verdant') -> executed: Started provisioning 'verdant']\n\nDroplet created: verdant";
    assert!(
        looks_like_hallucinated_tool_execution(fake_reply),
        "Must catch simulated `[action ... -> executed: ...]` text"
    );

    let sanitized = strip_synthetic_action_lines(fake_reply);
    assert!(!sanitized.contains("[action"));
    assert!(sanitized.contains("On it. Checking project..."));
    assert!(sanitized.contains("Droplet created: verdant"));

    // Normal Markdown responses must never false-positive
    let normal = "### Summary\n\n| Droplet | Status |\n|---|---|\n| `canvas-staging` | Running |\n\nClick **Approve & Run** below.";
    assert!(!looks_like_hallucinated_tool_execution(normal));
}

fn main() {
    desktop_identity_key_dpapi_persistence_roundtrip();
    println!("PASS: desktop_identity_key_dpapi_persistence_roundtrip");
    ecdsa_p256_p1363_and_der_verification_and_tamper_rejection();
    println!("PASS: ecdsa_p256_p1363_and_der_verification_and_tamper_rejection");
    sas_code_determinism_and_mitm_detection();
    println!("PASS: sas_code_determinism_and_mitm_detection");
    paired_mobile_device_crud_scopes_and_revocation();
    println!("PASS: paired_mobile_device_crud_scopes_and_revocation");
    mobile_bridge_config_validation_rules();
    println!("PASS: mobile_bridge_config_validation_rules");
    live_bridge_pairing_p256_auth_and_anti_replay_e2e();
    println!("PASS: live_bridge_pairing_p256_auth_and_anti_replay_e2e");
    provision_coordinator_tracks_active_and_transient_states();
    println!("PASS: provision_coordinator_tracks_active_and_transient_states");
    ssh_key_auto_dedup_and_log_activity_non_deadlock();
    println!("PASS: ssh_key_auto_dedup_and_log_activity_non_deadlock");
    subq_provider_temperature_and_stage_app_tool_schema();
    println!("PASS: subq_provider_temperature_and_stage_app_tool_schema");
    ai_anti_hallucination_guardrail_and_history_sanitizer();
    println!("PASS: ai_anti_hallucination_guardrail_and_history_sanitizer");
    println!("All 10 mobile_bridge_tests passed!");
}
