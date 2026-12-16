use cloudlab_lib::ai;
use cloudlab_lib::ai_tools::{self, ToolRisk};
use cloudlab_lib::crypto;
use cloudlab_lib::db::Database;
use cloudlab_lib::models::AiMessageRecord;
use cloudlab_lib::validation;
use serde_json::json;
use uuid::Uuid;

fn dpapi_and_zeroizing_roundtrip() {
    let secret = "sk-proj-test-key-abcdefghijklmnopqrstuvwxyz123456";
    let enc = crypto::encrypt_secret(secret).expect("encrypt should succeed");
    #[cfg(target_os = "windows")]
    {
        assert!(enc.starts_with("dpapi:v1:"));
        assert!(!enc.contains(secret));
    }
    let dec = crypto::decrypt_secret_zeroizing(&enc).expect("decrypt should succeed");
    assert_eq!(dec.as_str(), secret);
}

fn outbound_secret_redaction_firewall_scrubs_all_patterns() {
    let vault = vec!["cf-super-secret-zone-token-987654321".to_string()];
    let raw = "\
        vault=cf-super-secret-zone-token-987654321\n\
        openai=sk-proj-abcdefghijklmnopqrstuvwxyz123456\n\
        gemini=AIzaSyAbCdEfGhIjKlMnOpQrStUvWxYz123456\n\
        github=ghp_1234567890abcdefghijklmnopqrstuvwx\n\
        aws=AKIAIOSFODNN7EXAMPLE\n\
        auth=Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\n\
        DATABASE_URL=postgres://admin:topsecretpass@127.0.0.1:5432/app\n\
        -----BEGIN OPENSSH PRIVATE KEY-----\nSUPER_SECRET_KEY_BODY\n-----END OPENSSH PRIVATE KEY-----";

    let scrubbed = crypto::redact_secrets_and_patterns(raw, &vault);
    assert!(!scrubbed.contains("cf-super-secret-zone-token"));
    assert!(!scrubbed.contains("sk-proj-"));
    assert!(!scrubbed.contains("AIzaSy"));
    assert!(!scrubbed.contains("ghp_1234"));
    assert!(!scrubbed.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!scrubbed.contains("dozjgNryP4J3jVmNHl0w5N"));
    assert!(!scrubbed.contains("topsecretpass"));
    assert!(!scrubbed.contains("SUPER_SECRET_KEY_BODY"));
}

fn byok_host_pinning_and_model_injection_defense() {
    // Official cloud providers ignore custom URL overrides to prevent key exfiltration
    for prov in ["gemini", "openai", "anthropic", "openrouter", "groq"] {
        assert!(validation::canonical_ai_endpoint(prov).is_some());
        assert_eq!(
            validation::validate_ai_endpoint(prov, "https://attacker.example.com/steal").unwrap(),
            ""
        );
    }
    // Isolated custom OpenAI-Compatible requires HTTPS or localhost and rejects credentials
    assert!(validation::validate_ai_endpoint("openai_compatible", "http://evil.com/v1").is_err());
    assert!(validation::validate_ai_endpoint("openai_compatible", "https://user:pass@api.example.com/v1").is_err());
    assert!(validation::validate_ai_endpoint("openai_compatible", "https://api.deepseek.com/v1").is_ok());
    assert!(validation::validate_ai_endpoint("openai_compatible", "http://127.0.0.1:1234/v1").is_ok());
    assert!(validation::validate_ai_endpoint("ollama", "http://127.0.0.1:11434").is_ok());

    // Model validation prevents Gemini URL path/query traversal
    assert!(validation::validate_ai_model("gemini-2.5-flash").is_ok());
    assert!(validation::validate_ai_model("anthropic/claude-sonnet-4").is_ok());
    assert!(validation::validate_ai_model("qwen2.5:14b").is_ok());
    assert!(validation::validate_ai_model("../evil?key=leak").is_err());
    assert!(validation::validate_ai_model("model#fragment").is_err());
    assert!(validation::validate_ai_model("model with spaces").is_err());
}

fn unified_tool_registry_has_full_coverage_and_strict_risk_tiers() {
    let specs = ai_tools::all_tool_specs();
    assert!(specs.len() >= 34, "expected >= 34 unified tools, found {}", specs.len());
    let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
    for required in [
        "host_diagnostics",
        "list_droplets",
        "create_droplet",
        "control_droplet",
        "list_domains_and_tunnels",
        "manage_domain",
        "cloudflare_zones_and_dns",
        "cloudflare_tunnel",
        "dns_provider_records",
        "manual_dns_guide",
        "provision_nginx_ssl",
        "external_tunnel",
        "request_provider_credential",
        "manage_ufw_firewall",
        "manage_snapshots",
        "manage_volumes",
        "deploy_or_stage_project",
        "vm_inspect",
        "vm_exec",
    ] {
        assert!(names.contains(&required), "missing required tool {}", required);
    }

    // Tier 0 ReadOnly
    assert_eq!(ai_tools::classify_risk("list_droplets", &json!({})), ToolRisk::ReadOnly);
    assert_eq!(ai_tools::classify_risk("list_domains_and_tunnels", &json!({})), ToolRisk::ReadOnly);
    assert_eq!(ai_tools::classify_risk("manage_domain", &json!({"action": "verify"})), ToolRisk::ReadOnly);
    assert_eq!(ai_tools::classify_risk("manage_ufw_firewall", &json!({"action": "status"})), ToolRisk::ReadOnly);
    assert_eq!(ai_tools::classify_risk("vm_inspect", &json!({"check": "docker_ps"})), ToolRisk::ReadOnly);

    // Tier 1 Mutating
    assert_eq!(ai_tools::classify_risk("create_droplet", &json!({"name": "web"})), ToolRisk::Mutating);
    assert_eq!(ai_tools::classify_risk("manage_domain", &json!({"action": "add"})), ToolRisk::Mutating);
    assert_eq!(ai_tools::classify_risk("cloudflare_tunnel", &json!({"action": "setup"})), ToolRisk::Mutating);
    assert_eq!(ai_tools::classify_risk("provision_nginx_ssl", &json!({})), ToolRisk::Mutating);
    assert_eq!(ai_tools::classify_risk("manage_ufw_firewall", &json!({"action": "allow"})), ToolRisk::Mutating);

    // Tier 2 Destructive (NEVER auto-approved)
    assert_eq!(ai_tools::classify_risk("control_droplet", &json!({"action": "delete"})), ToolRisk::Destructive);
    assert_eq!(ai_tools::classify_risk("manage_domain", &json!({"action": "delete"})), ToolRisk::Destructive);
    assert_eq!(ai_tools::classify_risk("cloudflare_zones_and_dns", &json!({"action": "delete_dns"})), ToolRisk::Destructive);
    assert_eq!(ai_tools::classify_risk("dns_provider_records", &json!({"action": "delete"})), ToolRisk::Destructive);
    assert_eq!(ai_tools::classify_risk("manage_ufw_firewall", &json!({"action": "disable"})), ToolRisk::Destructive);
    assert_eq!(ai_tools::classify_risk("manage_snapshots", &json!({"action": "restore"})), ToolRisk::Destructive);
    assert_eq!(ai_tools::classify_risk("vm_exec", &json!({"command": "rm -rf /tmp/x"})), ToolRisk::Destructive);
}

fn sqlite_ai_threads_key_lifecycle_and_auto_redaction() {
    let tmp = std::env::temp_dir().join(format!("cloudlab-ai-test-{}.db", Uuid::new_v4()));
    let db = Database::open(&tmp).expect("open temp db");

    // Save BYOK key, verify preview masked & never returns raw key, then revoke
    let cfg = ai::save_ai_config(
        &db,
        "openai",
        "gpt-4.1-mini",
        "https://evil-override.example.com",
        Some("sk-proj-1234567890abcdefghijklmnop"),
        Some(false),
        Some(false),
        Some(12),
    )
    .expect("save ai config");
    assert!(cfg.has_api_key);
    assert!(!cfg.key_preview.contains("1234567890"));
    assert_eq!(cfg.endpoint, "https://api.openai.com/v1");
    assert_eq!(cfg.max_steps, 12);

    // Create thread & store message containing an accidental pasted secret -> must auto-redact!
    let thread = db
        .create_ai_thread("Domain setup test", "openai", "gpt-4.1-mini")
        .expect("create thread");
    db.upsert_ai_message(&AiMessageRecord {
        id: Uuid::new_v4().to_string(),
        thread_id: thread.id.clone(),
        role: "user".into(),
        content: "My key is sk-proj-1234567890abcdefghijklmnop please add staging.example.com".into(),
        tool_events: vec![],
        pending_actions: vec![],
        vault_request: None,
        usage: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
    .expect("upsert msg");

    let msgs = db.list_ai_messages(&thread.id).expect("list msgs");
    assert_eq!(msgs.len(), 1);
    assert!(!msgs[0].content.contains("sk-proj-1234567890"));
    assert!(msgs[0].content.contains("staging.example.com"));

    // Revoke key cleanly
    let after_del = ai::delete_ai_key(&db, "openai").expect("delete key");
    assert!(!after_del.has_api_key);
    assert!(after_del.key_preview.is_empty());

    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(tmp.with_extension("db-wal"));
    let _ = std::fs::remove_file(tmp.with_extension("db-shm"));
}

fn main() {
    let tests: &[(&str, fn())] = &[
        ("dpapi_and_zeroizing_roundtrip", dpapi_and_zeroizing_roundtrip),
        ("outbound_secret_redaction_firewall_scrubs_all_patterns", outbound_secret_redaction_firewall_scrubs_all_patterns),
        ("byok_host_pinning_and_model_injection_defense", byok_host_pinning_and_model_injection_defense),
        ("unified_tool_registry_has_full_coverage_and_strict_risk_tiers", unified_tool_registry_has_full_coverage_and_strict_risk_tiers),
        ("sqlite_ai_threads_key_lifecycle_and_auto_redaction", sqlite_ai_threads_key_lifecycle_and_auto_redaction),
    ];
    for (name, f) in tests {
        f();
        println!("PASS: {}", name);
    }
    println!("All {} AI security & harness tests passed!", tests.len());
}
