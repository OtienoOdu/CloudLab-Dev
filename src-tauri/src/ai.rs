use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::models::{AiChatMessage, AiChatResponse, AiConfig, AiProposedAction};
use serde_json::{json, Value};
use uuid::Uuid;

pub fn get_ai_config(db: &Database) -> AppResult<AiConfig> {
    let provider = db
        .get_kv_setting("ai_provider")?
        .unwrap_or_else(|| "gemini".into());
    let default_model = match provider.as_str() {
        "openai" => "gpt-4o-mini",
        "anthropic" => "claude-3-5-sonnet-latest",
        "ollama" => "llama3.1",
        _ => "gemini-2.5-flash",
    };
    let default_endpoint = match provider.as_str() {
        "ollama" => "http://127.0.0.1:11434",
        _ => "",
    };
    let model = db
        .get_kv_setting("ai_model")?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_model.into());
    let endpoint = db
        .get_kv_setting("ai_endpoint")?
        .unwrap_or_else(|| default_endpoint.into());
    let has_api_key = db.get_secret(&format!("ai_key_{}", provider))?.is_some();

    Ok(AiConfig {
        provider,
        model,
        endpoint,
        has_api_key,
    })
}

pub fn save_ai_config(
    db: &Database,
    provider: &str,
    model: &str,
    endpoint: &str,
    api_key: Option<&str>,
) -> AppResult<AiConfig> {
    let valid_endpoint = crate::validation::validate_ai_endpoint(provider, endpoint)?;
    db.set_kv_setting("ai_provider", provider)?;
    db.set_kv_setting("ai_model", model)?;
    db.set_kv_setting("ai_endpoint", &valid_endpoint)?;
    if let Some(k) = api_key {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            db.set_secret(&format!("ai_key_{}", provider), trimmed)?;
        }
    }
    get_ai_config(db)
}

fn build_system_prompt(db: &Database) -> String {
    let droplets = db.list_droplets().unwrap_or_default();
    let projects = db.list_projects().unwrap_or_default();
    let domains = db.list_domains().unwrap_or_default();

    let droplet_summary: Vec<String> = droplets
        .iter()
        .map(|d| {
            format!(
                "- {} (id={}, status={}, {}vCPU/{}MB/{}GB, SSH :{}, HTTP :{}, region={})",
                d.name,
                d.id,
                d.status.as_str(),
                d.vcpus,
                d.ram_mb,
                d.disk_gb,
                d.ssh_port,
                d.http_port,
                d.region
            )
        })
        .collect();

    let project_summary: Vec<String> = projects
        .iter()
        .map(|p| {
            format!(
                "- {} (id={}, source={}, status={}, services={})",
                p.name,
                p.id,
                p.source_type,
                p.status,
                p.services.len()
            )
        })
        .collect();

    let domain_summary: Vec<String> = domains
        .iter()
        .map(|d| format!("- {} (mode={}, ssl={})", d.domain, d.access_mode, d.ssl_status))
        .collect();

    format!(
        r#"You are CloudLab AI, an infrastructure assistant embedded inside the CloudLab desktop app (VirtualBox + Ubuntu Server LTS + Nginx + Cloudflare Tunnel).

Current Local Workspace State:
Droplets:
{droplets}

Projects:
{projects}

Domains:
{domains}

When the user asks you to perform a CloudLab action (such as creating a droplet, starting/stopping/rebooting/deleting a droplet, taking a snapshot, adding a UFW firewall rule, adding a port forward, or deploying a project), respond concisely AND include a JSON block fenced with ```cloudlab-actions containing an array of action objects so the user can approve and execute them directly in CloudLab.

Supported action tools and parameter schemas:
1. create_droplet: {{"name":"my-server","region":"nyc1","osImageId":"ubuntu-24.04","planId":"starter","vcpus":1,"ramMb":2048,"diskGb":25,"sshUser":"ubuntu"}}
2. start_droplet: {{"dropletId":"<uuid>"}}
3. stop_droplet: {{"dropletId":"<uuid>","force":false}}
4. reboot_droplet: {{"dropletId":"<uuid>"}}
5. delete_droplet: {{"dropletId":"<uuid>"}} (destructive: true)
6. create_snapshot: {{"dropletId":"<uuid>","name":"pre-deploy","description":"Before update"}}
7. manage_ufw_rule: {{"dropletId":"<uuid>","action":"allow","target":"80/tcp"}}
8. add_port_forward: {{"dropletId":"<uuid>","name":"api","protocol":"tcp","hostPort":8000,"guestPort":8000}}
9. deploy_project: {{"projectId":"<uuid>","dropletId":"<uuid>","environment":"production"}}

Example fenced action block:
```cloudlab-actions
[
  {{"tool":"create_droplet","summary":"Create Ubuntu 24.04 Droplet 'app-staging' (2 vCPU, 4 GB RAM, 40 GB disk)","destructive":false,"params":{{"name":"app-staging","region":"nyc1","osImageId":"ubuntu-24.04","planId":"developer","vcpus":2,"ramMb":4096,"diskGb":40,"sshUser":"ubuntu"}}}}
]
```

Rules:
- Never invent droplet IDs—only use IDs listed above.
- Keep responses practical, concise, and security-conscious. Never suggest running untrusted code on Windows."#,
        droplets = if droplet_summary.is_empty() {
            "  (none yet)".into()
        } else {
            droplet_summary.join("\n")
        },
        projects = if project_summary.is_empty() {
            "  (none yet)".into()
        } else {
            project_summary.join("\n")
        },
        domains = if domain_summary.is_empty() {
            "  (none yet)".into()
        } else {
            domain_summary.join("\n")
        },
    )
}

pub async fn chat(db: &Database, messages: Vec<AiChatMessage>) -> AppResult<AiChatResponse> {
    let cfg = get_ai_config(db)?;
    let system_prompt = build_system_prompt(db);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let raw_text = match cfg.provider.as_str() {
        "ollama" => {
            let base = if cfg.endpoint.trim().is_empty() {
                "http://127.0.0.1:11434"
            } else {
                cfg.endpoint.trim_end_matches('/')
            };
            let mut ollama_msgs = vec![json!({"role": "system", "content": system_prompt})];
            for m in &messages {
                ollama_msgs.push(json!({"role": m.role, "content": m.content}));
            }
            let resp = client
                .post(format!("{}/api/chat", base))
                .json(&json!({
                    "model": cfg.model,
                    "messages": ollama_msgs,
                    "stream": false
                }))
                .send()
                .await?;
            let status = resp.status();
            let body: Value = resp.json().await?;
            if !status.is_success() {
                return Err(CloudLabError::Network(format!(
                    "Ollama returned {}: {}",
                    status, body
                )));
            }
            body["message"]["content"]
                .as_str()
                .unwrap_or("")
                .to_string()
        }
        "openai" => {
            let api_key = db.get_secret("ai_key_openai")?.ok_or_else(|| {
                CloudLabError::Validation(
                    "OpenAI API key is not configured. Open Ask AI Settings to add your key or switch to local Ollama.".into(),
                )
            })?;
            let base = if cfg.endpoint.trim().is_empty() {
                "https://api.openai.com/v1"
            } else {
                cfg.endpoint.trim_end_matches('/')
            };
            let mut oai_msgs = vec![json!({"role": "system", "content": system_prompt})];
            for m in &messages {
                oai_msgs.push(json!({"role": m.role, "content": m.content}));
            }
            let resp = client
                .post(format!("{}/chat/completions", base))
                .bearer_auth(api_key)
                .json(&json!({
                    "model": cfg.model,
                    "messages": oai_msgs,
                    "temperature": 0.2
                }))
                .send()
                .await?;
            let status = resp.status();
            let body: Value = resp.json().await?;
            if !status.is_success() {
                return Err(CloudLabError::Network(format!(
                    "OpenAI API error ({}): {}",
                    status,
                    body["error"]["message"].as_str().unwrap_or("Request failed")
                )));
            }
            body["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("")
                .to_string()
        }
        "anthropic" => {
            let api_key = db.get_secret("ai_key_anthropic")?.ok_or_else(|| {
                CloudLabError::Validation(
                    "Anthropic API key is not configured. Add it in Ask AI Settings.".into(),
                )
            })?;
            let anth_msgs: Vec<Value> = messages
                .iter()
                .map(|m| json!({"role": m.role, "content": m.content}))
                .collect();
            let resp = client
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": cfg.model,
                    "max_tokens": 1400,
                    "system": system_prompt,
                    "messages": anth_msgs
                }))
                .send()
                .await?;
            let status = resp.status();
            let body: Value = resp.json().await?;
            if !status.is_success() {
                return Err(CloudLabError::Network(format!(
                    "Anthropic API error ({}): {}",
                    status,
                    body["error"]["message"].as_str().unwrap_or("Request failed")
                )));
            }
            body["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_string()
        }
        _ => {
            // Default: Google Gemini API
            let api_key = db.get_secret("ai_key_gemini")?.ok_or_else(|| {
                CloudLabError::Validation(
                    "Gemini API key is not configured. Click the gear icon in Ask AI to add a Gemini/OpenAI/Anthropic key, or select local Ollama.".into(),
                )
            })?;
            let contents: Vec<Value> = messages
                .iter()
                .map(|m| {
                    let role = if m.role == "assistant" { "model" } else { "user" };
                    json!({"role": role, "parts": [{"text": m.content}]})
                })
                .collect();
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                cfg.model
            );
            let resp = client
                .post(&url)
                .header("x-goog-api-key", api_key)
                .json(&json!({
                    "systemInstruction": {"parts": [{"text": system_prompt}]},
                    "contents": contents,
                    "generationConfig": {"temperature": 0.2}
                }))
                .send()
                .await?;
            let status = resp.status();
            let body: Value = resp.json().await?;
            if !status.is_success() {
                return Err(CloudLabError::Network(format!(
                    "Gemini API error ({}): {}",
                    status,
                    body["error"]["message"].as_str().unwrap_or("Request failed")
                )));
            }
            body["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_string()
        }
    };

    Ok(extract_actions_from_reply(&raw_text))
}

fn extract_actions_from_reply(raw: &str) -> AiChatResponse {
    let fence_start = "```cloudlab-actions";
    if let Some(start_idx) = raw.find(fence_start) {
        let after_header = &raw[start_idx + fence_start.len()..];
        if let Some(end_offset) = after_header.find("```") {
            let json_slice = after_header[..end_offset].trim();
            let clean_reply = format!(
                "{}{}",
                raw[..start_idx].trim(),
                after_header[end_offset + 3..].trim()
            )
            .trim()
            .to_string();

            if let Ok(items) = serde_json::from_str::<Vec<Value>>(json_slice) {
                let actions = items
                    .into_iter()
                    .filter_map(|v| {
                        let tool = v.get("tool")?.as_str()?.to_string();
                        let summary = v
                            .get("summary")
                            .and_then(|s| s.as_str())
                            .unwrap_or(&tool)
                            .to_string();
                        let destructive = v
                            .get("destructive")
                            .and_then(|b| b.as_bool())
                            .unwrap_or(tool == "delete_droplet");
                        let params = v.get("params").cloned().unwrap_or_else(|| json!({}));
                        Some(AiProposedAction {
                            id: Uuid::new_v4().to_string(),
                            tool,
                            summary,
                            destructive,
                            params,
                        })
                    })
                    .collect();

                return AiChatResponse {
                    reply: if clean_reply.is_empty() {
                        "I prepared the following CloudLab action(s) for your approval:".into()
                    } else {
                        clean_reply
                    },
                    proposed_actions: actions,
                };
            }
        }
    }

    AiChatResponse {
        reply: raw.trim().to_string(),
        proposed_actions: Vec::new(),
    }
}
