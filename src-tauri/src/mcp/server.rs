//! MCP Server Implementation
//!
//! Implements a JSON-RPC 2.0 server using axum that exposes zxySSH's
//! SSH/SFTP functionality following the Model Context Protocol (MCP).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::{
    extract::{FromRequestParts, Request, State},
    http::request::Parts,
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::remote_tools::{build_remote_rg_command, RemoteSearchOptions};
use crate::session::SessionManager;
use crate::sftp::helpers::{
    read_remote_range, resolve_remote_path, resolve_remote_upload_path, sftp_delete_path,
    sftp_mkdir_recursive, sha256_hex, write_remote_file, write_remote_file_with_options,
    write_verified_remote_file, WriteRemoteFileOptions,
};
use crate::sftp::{
    effective_directory_transfer_options, transfer_directory_to_sftp, DirectoryTransferMode,
};
use crate::storage::models::{AuthType, Server};
use crate::storage::Database;

use super::agent_input::SharedAgentInputTracker;
use super::binary::{clamp_range, decode_payload};
use super::pairing::{AuthenticatedAgent, PairingRegistry};
use super::pairing_http::{
    audit_label, handle_onboarding, handle_pair, handle_pair_request, handle_pair_status,
    require_paired_agent, PairRateLimiter,
};
use super::tools::{
    get_compact_agent_tool_definitions, get_compact_tool_definitions, is_agent_tool,
};

/// MCP protocol version
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Server name for MCP identification
const SERVER_NAME: &str = "zxyssh";

/// Server version for MCP identification
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Shared state for the MCP server
#[derive(Clone)]
pub struct McpState {
    /// Database for server configurations
    pub database: Arc<Database>,
    /// Session manager for SSH sessions
    pub session_manager: Arc<SessionManager>,
    activity_emitter: Option<Arc<dyn Fn(AgentActivityEvent) + Send + Sync>>,
    terminal_input_emitter: Option<Arc<dyn Fn(TerminalInputEvent) + Send + Sync>>,
    agent_input_tracker: Arc<SharedAgentInputTracker>,
    pub(super) pairing_registry: Option<Arc<std::sync::Mutex<PairingRegistry>>>,
    pub(super) pairing_limiter: Arc<std::sync::Mutex<PairRateLimiter>>,
    pub(super) pairing_poll_limiter: Arc<std::sync::Mutex<PairRateLimiter>>,
    agent_sessions: Arc<Mutex<HashMap<String, HashSet<String>>>>,
}

impl McpState {
    pub fn new(database: Arc<Database>, session_manager: Arc<SessionManager>) -> Self {
        let agent_input_tracker = session_manager.agent_input_tracker.clone();
        Self {
            database,
            session_manager,
            activity_emitter: None,
            terminal_input_emitter: None,
            agent_input_tracker,
            pairing_registry: None,
            pairing_limiter: Arc::new(std::sync::Mutex::new(PairRateLimiter::default())),
            pairing_poll_limiter: Arc::new(std::sync::Mutex::new(PairRateLimiter::with_quota(
                super::pairing_http::MAX_POLL_REQUESTS_PER_PEER,
            ))),
            agent_sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_pairing_registry(
        mut self,
        registry: Arc<std::sync::Mutex<PairingRegistry>>,
    ) -> Self {
        self.pairing_registry = Some(registry);
        self
    }

    pub fn with_activity_emitter(
        mut self,
        emitter: Arc<dyn Fn(AgentActivityEvent) + Send + Sync>,
    ) -> Self {
        self.activity_emitter = Some(emitter);
        self
    }

    pub fn with_terminal_input_emitter(
        mut self,
        emitter: Arc<dyn Fn(TerminalInputEvent) + Send + Sync>,
    ) -> Self {
        self.terminal_input_emitter = Some(emitter);
        self
    }

    pub fn with_agent_input_tracker(mut self, tracker: Arc<SharedAgentInputTracker>) -> Self {
        self.agent_input_tracker = tracker;
        self
    }

    fn emit_activity(&self, event: AgentActivityEvent) -> Result<(), String> {
        self.database
            .agent_activity_record(&event)
            .map_err(|error| format!("Agent activity could not be recorded: {error}"))?;
        if let Some(emitter) = &self.activity_emitter {
            emitter(event);
        }
        Ok(())
    }

    fn emit_terminal_input(&self, session_id: &str, text: String, kind: TerminalInputKind) {
        if let Some(emitter) = &self.terminal_input_emitter {
            emitter(TerminalInputEvent {
                id: Uuid::new_v4().to_string(),
                session_id: session_id.to_string(),
                text,
                kind,
                timestamp: chrono::Utc::now().timestamp_millis(),
            });
        }
    }

    async fn require_agent_session(
        &self,
        agent: &AuthenticatedAgent,
        session_ref: &str,
    ) -> Result<String, String> {
        let session = resolve_session(self, session_ref)
            .await
            .map_err(|_| "Agent is not authorized to access this session".to_string())?;
        let owns_session = self
            .agent_sessions
            .lock()
            .map_err(|_| "Session authorization state is unavailable".to_string())?
            .get(&agent.id)
            .is_some_and(|sessions| sessions.contains(&session.id));
        if !owns_session {
            return Err("Agent is not authorized to access this session".to_string());
        }
        Ok(session.id.clone())
    }

    fn record_agent_session(
        &self,
        agent: &AuthenticatedAgent,
        session_id: String,
    ) -> Result<(), String> {
        self.agent_sessions
            .lock()
            .map_err(|_| "Session authorization state is unavailable".to_string())?
            .entry(agent.id.clone())
            .or_default()
            .insert(session_id);
        Ok(())
    }

    fn forget_agent_session(&self, agent: &AuthenticatedAgent, session_id: &str) {
        if let Ok(mut sessions) = self.agent_sessions.lock() {
            if let Some(owned) = sessions.get_mut(&agent.id) {
                owned.remove(session_id);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentActivityEvent {
    pub id: String,
    pub tool: String,
    pub summary: String,
    pub status: AgentActivityStatus,
    pub session_id: Option<String>,
    pub timestamp: i64,
    /// Which paired Agent caused this operation. `None` for records written
    /// before LAN Agents existed and for operations from the local loopback
    /// gateway, where there is only one caller.
    #[serde(default)]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentActivityStatus {
    Started,
    Succeeded,
    Failed,
}

/// The presentation role of an agent terminal event.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TerminalInputKind {
    /// A complete command submitted to the shared PTY (shown in the activity notice).
    Input,
    /// Printable text about to be typed into the PTY (decorated inline).
    Typing,
    /// A command executed through a separate SSH exec channel.
    Exec,
}

/// Emitted when the agent drives the terminal so the GUI can distinguish its
/// input from human keystrokes without writing synthetic bytes into the PTY.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInputEvent {
    pub id: String,
    pub session_id: String,
    pub text: String,
    pub kind: TerminalInputKind,
    pub timestamp: i64,
}

/// MCP Server
pub struct McpServer {
    state: McpState,
}

impl McpServer {
    /// Create a new MCP server with the given database and session manager
    pub fn new(database: Arc<Database>, session_manager: Arc<SessionManager>) -> Self {
        Self {
            state: McpState::new(database, session_manager),
        }
    }

    pub fn with_activity_emitter(
        mut self,
        emitter: Arc<dyn Fn(AgentActivityEvent) + Send + Sync>,
    ) -> Self {
        self.state = self.state.with_activity_emitter(emitter);
        self
    }

    pub fn with_terminal_input_emitter(
        mut self,
        emitter: Arc<dyn Fn(TerminalInputEvent) + Send + Sync>,
    ) -> Self {
        self.state = self.state.with_terminal_input_emitter(emitter);
        self
    }

    pub fn with_agent_input_tracker(mut self, tracker: Arc<SharedAgentInputTracker>) -> Self {
        self.state = self.state.with_agent_input_tracker(tracker);
        self
    }

    pub fn with_pairing_registry(
        mut self,
        registry: Arc<std::sync::Mutex<PairingRegistry>>,
    ) -> Self {
        self.state = self.state.with_pairing_registry(registry);
        self
    }

    /// HTTP surface for a LAN-facing service: every MCP route requires a paired
    /// Agent bearer token, and only `/health`, `/pair`, `/pair/request` and
    /// `/pair/status` stay reachable without one. Pairing is additionally bounded
    /// by the per-peer request limiter.
    pub fn router_with_pairing(&self) -> Router {
        const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
        let state = self.state.clone();
        Router::new()
            .route("/health", get(handle_health))
            .route("/.well-known/zxyssh-mcp.json", get(handle_onboarding))
            .route("/pair", post(handle_pair))
            .route("/pair/request", post(handle_pair_request))
            .route("/pair/status", post(handle_pair_status))
            .route("/", post(handle_jsonrpc))
            .route("/mcp", post(handle_jsonrpc))
            .with_state(state.clone())
            .layer(middleware::from_fn_with_state(state, require_paired_agent))
            .layer(axum::extract::DefaultBodyLimit::max(MAX_REQUEST_BYTES))
    }

    pub fn router(&self, bearer_token: String) -> Router {
        Router::new()
            .route("/health", get(handle_health))
            .route("/", post(handle_jsonrpc))
            .route("/mcp", post(handle_jsonrpc))
            .with_state(self.state.clone())
            .layer(middleware::from_fn_with_state(
                Arc::new(bearer_token),
                require_bearer_token,
            ))
    }
}

async fn require_bearer_token(
    State(expected): State<Arc<String>>,
    request: Request,
    next: Next,
) -> Response {
    let provided = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));

    let authorized = provided
        .map(|token| bool::from(token.as_bytes().ct_eq(expected.as_bytes())))
        .unwrap_or(false);

    if !authorized {
        let mut response = (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return response;
    }

    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn handle_health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "server": SERVER_NAME,
        "version": SERVER_VERSION,
        "protocolVersion": MCP_PROTOCOL_VERSION
    }))
}

// === JSON-RPC 2.0 Types ===

/// JSON-RPC 2.0 Request
#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

/// JSON-RPC 2.0 Response
#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

/// JSON-RPC 2.0 Error
#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

impl JsonRpcResponse {
    fn success(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    fn error(id: Option<Value>, code: i32, message: String, data: Option<Value>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message,
                data,
            }),
        }
    }
}

// JSON-RPC error codes
#[allow(dead_code)]
const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
#[allow(dead_code)]
const INTERNAL_ERROR: i32 = -32603;

// === Request Handler ===

/// The paired Agent that authenticated the current request. Requests arriving
/// through the loopback desktop gateway carry no paired identity, so the
/// rejection type is infallible and the audit label falls back to `local`.
pub struct RequestAgent(Option<AuthenticatedAgent>);

#[async_trait::async_trait]
impl<S> FromRequestParts<S> for RequestAgent
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(parts.extensions.get::<AuthenticatedAgent>().cloned()))
    }
}

async fn handle_jsonrpc(
    State(state): State<McpState>,
    RequestAgent(agent): RequestAgent,
    Json(request): Json<JsonRpcRequest>,
) -> Response {
    let agent_label = audit_label(agent.as_ref());

    // JSON-RPC notifications carry no id and must not receive a response body.
    if request.id.is_none() {
        if request.jsonrpc != "2.0" || !request.method.starts_with("notifications/") {
            return (
                StatusCode::BAD_REQUEST,
                Json(JsonRpcResponse::error(
                    None,
                    INVALID_REQUEST,
                    "Expected a JSON-RPC notification".to_string(),
                    None,
                )),
            )
                .into_response();
        }
        return StatusCode::ACCEPTED.into_response();
    }

    // Validate JSON-RPC version
    if request.jsonrpc != "2.0" {
        return (
            StatusCode::OK,
            Json(JsonRpcResponse::error(
                request.id,
                INVALID_REQUEST,
                "Invalid JSON-RPC version".to_string(),
                None,
            )),
        )
            .into_response();
    }

    // Route to appropriate handler
    let result = match request.method.as_str() {
        "initialize" => handle_initialize(request.params).await,
        "notifications/initialized" => Ok(json!({})),
        "ping" => Ok(json!({})),
        "tools/list" => handle_tools_list(agent.as_ref()).await,
        "tools/call" => {
            handle_tools_call(&state, request.params, Some(&agent_label), agent.as_ref()).await
        }
        _ => Err((
            METHOD_NOT_FOUND,
            format!("Unknown method: {}", request.method),
        )),
    };

    match result {
        Ok(value) => (
            StatusCode::OK,
            Json(JsonRpcResponse::success(request.id, value)),
        )
            .into_response(),
        Err((code, message)) => {
            log::warn!("[MCP] {agent_label} called {}: {message}", request.method);
            (
                StatusCode::OK,
                Json(JsonRpcResponse::error(request.id, code, message, None)),
            )
                .into_response()
        }
    }
}

// === MCP Protocol Handlers ===

/// Handle the `initialize` method
async fn handle_initialize(_params: Option<Value>) -> Result<Value, (i32, String)> {
    Ok(json!({
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "capabilities": {
            "tools": {}
        },
        "serverInfo": {
            "name": SERVER_NAME,
            "version": SERVER_VERSION
        }
    }))
}

async fn handle_tools_list(agent: Option<&AuthenticatedAgent>) -> Result<Value, (i32, String)> {
    let tools = if agent.is_some() {
        get_compact_agent_tool_definitions()
    } else {
        get_compact_tool_definitions()
    };
    Ok(json!({
        "tools": tools
    }))
}

/// Handle the `tools/call` method
async fn handle_tools_call(
    state: &McpState,
    params: Option<Value>,
    agent: Option<&str>,
    paired_agent: Option<&AuthenticatedAgent>,
) -> Result<Value, (i32, String)> {
    let params = params.ok_or((INVALID_PARAMS, "Missing params".to_string()))?;

    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or((INVALID_PARAMS, "Missing tool name".to_string()))?;

    if paired_agent.is_some() && !is_agent_tool(name) {
        return Err((
            METHOD_NOT_FOUND,
            format!("Tool '{}' is not available to paired Agents", name),
        ));
    }

    let mut arguments = params.get("arguments").cloned().unwrap_or(json!({}));
    let mut authorized_session_id = None;
    if let Some(paired_agent) = paired_agent {
        if name == "session_create" {
            if arguments
                .get("server_name")
                .and_then(Value::as_str)
                .is_none()
            {
                return Err((
                    INVALID_PARAMS,
                    "Paired Agents must create sessions by server_name".to_string(),
                ));
            }
            let mut forced_arguments = arguments.clone();
            forced_arguments["force_new"] = json!(true);
            arguments = forced_arguments;
        } else if matches!(
            name,
            "session_send_input"
                | "session_sudo"
                | "session_read"
                | "session_resize"
                | "session_kill"
                | "sftp_ls"
                | "sftp_read"
                | "sftp_write"
                | "sftp_put_bytes"
                | "sftp_get_bytes"
        ) {
            if name == "session_kill" && arguments.get("all").and_then(Value::as_bool) == Some(true)
            {
                return Err((
                    INVALID_PARAMS,
                    "Paired Agents may only terminate their own sessions".to_string(),
                ));
            }
            let session_id = arguments.get("session_id").and_then(Value::as_str).ok_or((
                INVALID_PARAMS,
                "Missing required field: session_id".to_string(),
            ))?;
            authorized_session_id = Some(
                state
                    .require_agent_session(paired_agent, session_id)
                    .await
                    .map_err(|message| (INVALID_PARAMS, message))?,
            );
        }
    }

    let activity_id = Uuid::new_v4().to_string();
    let summary = activity_summary(name, &arguments);
    let session_id = arguments
        .get("session_id")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    state
        .emit_activity(AgentActivityEvent {
            id: activity_id.clone(),
            tool: name.to_string(),
            summary: summary.clone(),
            status: AgentActivityStatus::Started,
            session_id: session_id.clone(),
            timestamp: chrono::Utc::now().timestamp_millis(),
            agent: agent.map(str::to_string),
        })
        .map_err(|error| (INTERNAL_ERROR, error))?;

    // Execute the tool
    let mut result = execute_tool(state, name, &arguments, agent, paired_agent.is_some()).await;

    if result.is_ok() {
        if let Some(paired_agent) = paired_agent {
            if name == "session_create" {
                let created_id = result
                    .as_ref()
                    .ok()
                    .and_then(|content| serde_json::from_str::<Value>(content).ok())
                    .and_then(|value| value.get("id").and_then(Value::as_str).map(str::to_string));
                match created_id {
                    Some(id) => match state.session_manager.resolve(&id).await {
                        Ok(session) => {
                            if let Err(error) =
                                state.record_agent_session(paired_agent, session.id.clone())
                            {
                                result = Err(error);
                            }
                        }
                        Err(error) => result = Err(error.to_string()),
                    },
                    None => result = Err("Session creation returned no session id".to_string()),
                }
            } else if name == "session_kill" {
                if let Some(session_id) = authorized_session_id.as_deref() {
                    state.forget_agent_session(paired_agent, session_id);
                }
            }
        }
    }

    match result {
        Ok(content) => {
            let session_id = if name == "session_create" {
                serde_json::from_str::<Value>(&content)
                    .ok()
                    .and_then(|value| value.get("id").and_then(Value::as_str).map(str::to_string))
            } else {
                session_id
            };
            if let Err(error) = state.emit_activity(AgentActivityEvent {
                id: activity_id,
                tool: name.to_string(),
                summary,
                status: AgentActivityStatus::Succeeded,
                session_id,
                timestamp: chrono::Utc::now().timestamp_millis(),
                agent: agent.map(str::to_string),
            }) {
                log::error!("Operation completed; completion audit failed: {error}");
            }
            Ok(json!({
                "content": [{
                    "type": "text",
                    "text": content
                }]
            }))
        }
        Err(err) => {
            if let Err(error) = state.emit_activity(AgentActivityEvent {
                id: activity_id,
                tool: name.to_string(),
                summary,
                status: AgentActivityStatus::Failed,
                session_id,
                timestamp: chrono::Utc::now().timestamp_millis(),
                agent: agent.map(str::to_string),
            }) {
                log::error!("Failed operation completion audit could not be saved: {error}");
            }
            Ok(json!({
                "content": [{
                    "type": "text",
                    "text": format!("Error: {}", err)
                }],
                "isError": true
            }))
        }
    }
}

fn activity_summary(name: &str, args: &Value) -> String {
    let detail = match name {
        "exec" => args.get("command").and_then(Value::as_str),
        "session_create" => args
            .get("server_name")
            .or_else(|| args.get("server_id"))
            .and_then(Value::as_str),
        "session_send_input" => {
            Some("Terminal input submission; complete commands are recorded separately")
        }
        "sftp_ls" | "sftp_mkdir" | "sftp_rm" | "sftp_read" | "sftp_write" | "sftp_put_bytes"
        | "sftp_get_bytes" | "get_content" | "edit_file" | "add_file" => {
            args.get("path").and_then(Value::as_str)
        }
        "sftp_upload" | "sftp_upload_directory" | "sftp_sync_directory" => args
            .get("remote_path")
            .or_else(|| args.get("local_path"))
            .and_then(Value::as_str),
        "sftp_download" => args
            .get("remote_path")
            .or_else(|| args.get("local_path"))
            .and_then(Value::as_str),
        "sftp_mv" => args.get("source").and_then(Value::as_str),
        "rg" => args.get("pattern").and_then(Value::as_str),
        _ => args.get("session_id").and_then(Value::as_str),
    };

    let Some(detail) = detail else {
        return name.replace('_', " ");
    };
    // Exec commands must remain complete in the UI and durable history.
    if name == "exec" {
        return detail.to_string();
    }
    let detail = detail.replace(['\r', '\n'], " ");
    let detail = if detail.chars().count() > 160 {
        format!("{}...", detail.chars().take(157).collect::<String>())
    } else {
        detail
    };
    format!("{}: {}", name.replace('_', " "), detail)
}

// === Tool Execution ===

/// Execute a tool by name — public wrapper for use by stdio transport.
pub async fn execute_tool_public(
    state: &McpState,
    name: &str,
    args: &Value,
    agent: Option<&str>,
) -> Result<String, String> {
    // Both transports use the exact same guarded/audited entry point.
    let response = handle_tools_call(
        state,
        Some(json!({"name": name, "arguments": args})),
        agent,
        None,
    )
    .await
    .map_err(|(_, message)| message)?;
    let content = response["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if response["isError"].as_bool().unwrap_or(false) {
        Err(content)
    } else {
        Ok(content)
    }
}

async fn execute_tool(
    state: &McpState,
    name: &str,
    args: &Value,
    agent: Option<&str>,
    paired_agent: bool,
) -> Result<String, String> {
    match name {
        // Server Management
        "server_list" => tool_server_list(state, args, paired_agent).await,
        "server_add" => tool_server_add(state, args).await,
        "server_get" => tool_server_get(state, args).await,
        "server_update" => tool_server_update(state, args).await,
        "server_delete" => tool_server_delete(state, args).await,

        // Session Management
        "session_list" => tool_session_list(state).await,
        "session_create" => tool_session_create(state, args).await,
        "session_attach" => tool_session_attach(state, args).await,
        "session_detach" => tool_session_detach(state, args).await,
        "session_kill" => tool_session_kill(state, args).await,
        "session_send_input" => tool_session_send_input(state, args, agent).await,
        "session_sudo" => tool_session_sudo(state, args).await,
        "session_read" => tool_session_read(state, args).await,
        "session_resize" => tool_session_resize(state, args).await,

        // Command Execution
        "exec" => tool_exec(state, args).await,
        "rg" => tool_remote_rg(state, args).await,

        // SFTP Operations
        "sftp_ls" => tool_sftp_ls(state, args).await,
        "sftp_upload" => tool_sftp_upload(state, args).await,
        "sftp_upload_directory" => {
            tool_sftp_upload_directory(state, args, DirectoryTransferMode::Upload).await
        }
        "sftp_sync_directory" => {
            tool_sftp_upload_directory(state, args, DirectoryTransferMode::Sync).await
        }
        "sftp_download" => tool_sftp_download(state, args).await,
        "sftp_mkdir" => tool_sftp_mkdir(state, args).await,
        "sftp_rm" => tool_sftp_rm(state, args).await,
        "sftp_mv" => tool_sftp_mv(state, args).await,
        "sftp_read" => tool_sftp_read(state, args).await,
        "sftp_write" => tool_sftp_write(state, args).await,
        "sftp_put_bytes" => tool_sftp_put_bytes(state, args).await,
        "sftp_get_bytes" => tool_sftp_get_bytes(state, args).await,
        "get_content" => tool_sftp_read(state, args).await,
        "edit_file" => tool_edit_file(state, args).await,
        "add_file" => tool_add_file(state, args).await,

        _ => Err(format!("Unknown tool: {}", name)),
    }
}

// === Server Management Tool Implementations ===

async fn tool_server_list(
    state: &McpState,
    args: &Value,
    paired_agent: bool,
) -> Result<String, String> {
    let group_id = args.get("group_id").and_then(|v| v.as_str());
    let tags: Option<Vec<String>> = args
        .get("tags")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let servers = state
        .database
        .server_list(group_id, tags.as_deref())
        .map_err(|e| e.to_string())?;

    let server_ids: Vec<&str> = servers.iter().map(|server| server.id.as_str()).collect();
    let compact: Vec<Value> = servers
        .iter()
        .map(|server| {
            if paired_agent {
                json!({
                    "id": unique_short_id(&server.id, &server_ids),
                    "name": &server.name,
                })
            } else {
                json!({
                    "id": unique_short_id(&server.id, &server_ids),
                    "name": &server.name,
                    "host": &server.host,
                    "port": server.port,
                    "user": &server.username,
                    "auth": &server.auth_type,
                })
            }
        })
        .collect();
    serde_json::to_string(&compact).map_err(|e| e.to_string())
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn unique_short_id<'a>(id: &'a str, ids: &[&str]) -> &'a str {
    let mut length = id.len().min(8);
    while length < id.len()
        && ids
            .iter()
            .any(|candidate| *candidate != id && candidate.starts_with(&id[..length]))
    {
        length += 1;
    }
    &id[..length]
}

fn resolve_server_id(state: &McpState, reference: &str) -> Result<String, String> {
    if state
        .database
        .server_get(reference)
        .map_err(|e| e.to_string())?
        .is_some()
    {
        return Ok(reference.to_string());
    }
    if let Some(server) = state
        .database
        .server_get_by_name(reference)
        .map_err(|e| e.to_string())?
    {
        return Ok(server.id);
    }
    let needle = reference.to_ascii_lowercase();
    if needle.len() < 4 {
        return Err(format!("Server reference '{}' is too short", reference));
    }
    let matches: Vec<_> = state
        .database
        .server_list(None, None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|server| server.id.to_ascii_lowercase().starts_with(&needle))
        .collect();
    match matches.as_slice() {
        [server] => Ok(server.id.clone()),
        [] => Err(format!("Server not found: {}", reference)),
        _ => Err(format!("Ambiguous server reference: {}", reference)),
    }
}

async fn resolve_session(
    state: &McpState,
    reference: &str,
) -> Result<Arc<crate::session::Session>, String> {
    state
        .session_manager
        .resolve(reference)
        .await
        .map_err(|e| e.to_string())
}

async fn tool_server_add(state: &McpState, args: &Value) -> Result<String, String> {
    let name = args
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: name")?;
    let host = args
        .get("host")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: host")?;
    let port = args.get("port").and_then(|v| v.as_u64()).unwrap_or(22) as u16;
    let username = args
        .get("username")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: username")?;
    let auth_type_str = args
        .get("auth_type")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: auth_type")?;

    let auth_type = match auth_type_str {
        "password" => AuthType::Password,
        "key" => AuthType::Key,
        "key_with_passphrase" => AuthType::KeyWithPassphrase,
        _ => return Err(format!("Invalid auth_type: {}", auth_type_str)),
    };

    let group_id = args
        .get("group_id")
        .and_then(|v| v.as_str())
        .map(String::from);
    let tags: Vec<String> = args
        .get("tags")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let mut server = Server {
        id: String::new(),
        name: name.to_string(),
        host: host.to_string(),
        port,
        username: username.to_string(),
        auth_type,
        credential_id: None,
        group_id,
        tags,
        created_at: 0,
        updated_at: 0,
        jump_host_id: None,
        post_login_command: None,
        agent_forwarding: false,
        encoding: crate::storage::models::default_encoding(),
    };

    state
        .database
        .server_add(&mut server)
        .map_err(|e| e.to_string())?;

    Ok(format!(
        "Server '{}' added successfully with ID: {}",
        server.name,
        short_id(&server.id)
    ))
}

async fn tool_server_get(state: &McpState, args: &Value) -> Result<String, String> {
    let server = if let Some(id) = args.get("id").and_then(|v| v.as_str()) {
        state
            .database
            .server_get(&resolve_server_id(state, id)?)
            .map_err(|e| e.to_string())?
    } else if let Some(name) = args.get("name").and_then(|v| v.as_str()) {
        state
            .database
            .server_get_by_name(name)
            .map_err(|e| e.to_string())?
    } else {
        return Err("Either 'id' or 'name' must be provided".to_string());
    };

    match server {
        Some(s) => serde_json::to_string(&json!({"id": short_id(&s.id), "name": s.name, "host": s.host, "port": s.port, "user": s.username, "auth": s.auth_type})).map_err(|e| e.to_string()),
        None => Err("Server not found".to_string()),
    }
}

async fn tool_server_update(state: &McpState, args: &Value) -> Result<String, String> {
    let id = args
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: id")?;
    let id = resolve_server_id(state, id)?;

    let mut server = state
        .database
        .server_get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("Server not found")?;

    // Update fields if provided
    if let Some(name) = args.get("name").and_then(|v| v.as_str()) {
        server.name = name.to_string();
    }
    if let Some(host) = args.get("host").and_then(|v| v.as_str()) {
        server.host = host.to_string();
    }
    if let Some(port) = args.get("port").and_then(|v| v.as_u64()) {
        server.port = port as u16;
    }
    if let Some(username) = args.get("username").and_then(|v| v.as_str()) {
        server.username = username.to_string();
    }
    if let Some(auth_type_str) = args.get("auth_type").and_then(|v| v.as_str()) {
        server.auth_type = match auth_type_str {
            "password" => AuthType::Password,
            "key" => AuthType::Key,
            "key_with_passphrase" => AuthType::KeyWithPassphrase,
            _ => return Err(format!("Invalid auth_type: {}", auth_type_str)),
        };
    }
    if let Some(group_id) = args.get("group_id") {
        server.group_id = group_id.as_str().map(String::from);
    }
    if let Some(tags) = args.get("tags") {
        server.tags = serde_json::from_value(tags.clone()).map_err(|e| e.to_string())?;
    }

    state
        .database
        .server_update(&server)
        .map_err(|e| e.to_string())?;

    Ok(format!("Server '{}' updated successfully", server.name))
}

async fn tool_server_delete(state: &McpState, args: &Value) -> Result<String, String> {
    let id = args
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: id")?;
    let id = resolve_server_id(state, id)?;

    // Terminate live sessions first so nothing keeps using the doomed config.
    // Lifecycle cleanup in SessionManager also stops their tunnels and
    // recordings.
    let killed_sessions = state
        .session_manager
        .kill_by_server_id(&id)
        .await
        .map_err(|e| format!("Failed to close sessions for server: {}", e))?;

    state
        .database
        .server_delete(&id)
        .map_err(|e| e.to_string())?;

    if killed_sessions.is_empty() {
        Ok(format!("Server '{}' deleted successfully", short_id(&id)))
    } else {
        Ok(format!(
            "Server '{}' deleted successfully (stopped {} active session(s))",
            short_id(&id),
            killed_sessions.len()
        ))
    }
}

// === Session Management Tool Implementations ===

async fn tool_session_list(state: &McpState) -> Result<String, String> {
    let sessions = state.session_manager.list().await;
    let session_ids: Vec<&str> = sessions.iter().map(|session| session.id.as_str()).collect();
    let compact: Vec<Value> = sessions
        .iter()
        .map(|session| {
            json!({
                "id": unique_short_id(&session.id, &session_ids),
                "server": &session.server_name,
                "state": &session.state,
                "clients": session.clients,
            })
        })
        .collect();
    serde_json::to_string(&compact).map_err(|e| e.to_string())
}

async fn tool_session_create(state: &McpState, args: &Value) -> Result<String, String> {
    // Resolve the server name: either from server_name directly or by looking up server_id
    let server_name = if let Some(name) = args.get("server_name").and_then(|v| v.as_str()) {
        name.to_string()
    } else if let Some(server_id) = args.get("server_id").and_then(|v| v.as_str()) {
        let server = state
            .database
            .server_get(&resolve_server_id(state, server_id)?)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Server not found: {}", server_id))?;
        server.name
    } else {
        return Err("Either 'server_id' or 'server_name' must be provided".to_string());
    };

    let force_new = args
        .get("force_new")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if !force_new {
        if let Some(session) = state
            .session_manager
            .find_reusable_by_server_name(&server_name)
            .await
        {
            return serde_json::to_string(&json!({"id": short_id(&session.id), "server": session.server_name, "state": session.get_state().await, "clients": session.client_count().await}))
                .map_err(|error| error.to_string());
        }
    }

    // Look up saved credentials for this server
    let cred = state
        .database
        .credential_get(&server_name)
        .map_err(|e| format!("Failed to look up credentials: {}", e))?
        .ok_or_else(|| {
            format!(
                "No saved credentials for server '{}'. Please save credentials in the zxySSH GUI first.",
                server_name
            )
        })?;

    // Convert the stored credential. Imported profiles may keep only a local
    // private-key path, which is resolved immediately before connecting.
    let ssh_cred = crate::session::SshCredential::from_stored(cred).map_err(|error| {
        format!(
            "Failed to load credentials for '{}': {}",
            server_name, error
        )
    })?;

    // Create a real terminal session so the GUI and Agent share the same PTY.
    let session = state
        .session_manager
        .create_with_credentials(
            &server_name,
            ssh_cred,
            Some(crate::ssh::PtyConfig::default()),
        )
        .await
        .map_err(|e| format!("Failed to connect to '{}': {}", server_name, e))?;

    let info = session.get_info().await;
    serde_json::to_string(&json!({"id": short_id(&info.id), "server": info.server_name, "state": info.state, "clients": info.clients})).map_err(|e| e.to_string())
}

async fn tool_session_attach(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let session = resolve_session(state, session_id).await?;

    session.attach().await;

    Ok(format!(
        "Attached to session '{}'. Client count: {}",
        session_id,
        session.client_count().await
    ))
}

async fn tool_session_detach(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let session = resolve_session(state, session_id).await?;

    session.detach().await;

    Ok(format!(
        "Detached from session '{}'. Client count: {}",
        session_id,
        session.client_count().await
    ))
}

async fn tool_session_kill(state: &McpState, args: &Value) -> Result<String, String> {
    let kill_all = args.get("all").and_then(|v| v.as_bool()).unwrap_or(false);

    if kill_all {
        state
            .session_manager
            .kill_all()
            .await
            .map_err(|e| e.to_string())?;
        Ok("All sessions terminated".to_string())
    } else {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or("Missing 'session_id' or 'all' parameter")?;
        let session = resolve_session(state, session_id).await?;

        state
            .session_manager
            .kill(&session.id)
            .await
            .map_err(|e| e.to_string())?;

        Ok(format!("Session '{}' terminated", session_id))
    }
}

async fn tool_session_send_input(
    state: &McpState,
    args: &Value,
    agent: Option<&str>,
) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(Value::as_str)
        .ok_or("Missing required field: session_id")?;
    let data_arg = args.get("data").and_then(Value::as_str).unwrap_or_default();
    let mut keys_arg = Vec::new();
    if let Some(keys) = args.get("keys").and_then(Value::as_array) {
        for key in keys {
            keys_arg.push(key.as_str().ok_or("keys must contain strings")?.to_string());
        }
    }
    let append_enter = args
        .get("append_enter")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut data = data_arg.as_bytes().to_vec();
    for key in &keys_arg {
        data.extend_from_slice(named_key_bytes(key)?);
    }
    if append_enter {
        data.push(b'\r');
    }

    if data.is_empty() {
        return Err("Provide data, keys, or append_enter=true".to_string());
    }

    let session = resolve_session(state, session_id).await?;
    let resolved_session_id = session.id.clone();

    // Keep the tracker transaction open until approval and the PTY write both
    // succeed. If either fails, rolling back prevents a denied split command
    // from being submitted later with a bare Enter that appears harmless.
    let _session_input_guard = state
        .agent_input_tracker
        .lock_session(&resolved_session_id)
        .await;
    let (tracker_checkpoint, executed_commands, redact) = state
        .agent_input_tracker
        .checkpoint_and_observe_sensitive(
            &resolved_session_id,
            data_arg,
            &keys_arg,
            append_enter,
            args.get("sensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )
        .await;

    let mut input_events = Vec::new();
    for command in executed_commands {
        let event = AgentActivityEvent {
            id: Uuid::new_v4().to_string(),
            tool: "mcp.input".into(),
            summary: if redact {
                "[sensitive input omitted]".into()
            } else {
                command.command
            },
            status: AgentActivityStatus::Started,
            session_id: Some(resolved_session_id.clone()),
            timestamp: chrono::Utc::now().timestamp_millis(),
            agent: agent.map(str::to_string),
        };
        if let Err(error) = state.emit_activity(event.clone()) {
            state.agent_input_tracker.restore(tracker_checkpoint).await;
            return Err(error);
        }
        input_events.push(event);
    }

    // Emit printable typing immediately before the PTY write. This lets the UI
    // decorate split input calls at the actual cursor position; command notices
    // above remain whole and are emitted only when Enter submits the line.
    let typing_text = data_arg.trim_end_matches(['\r', '\n']);
    if !redact
        && !typing_text.is_empty()
        && typing_text
            .chars()
            .all(|ch| !ch.is_control() || matches!(ch, '\r' | '\n'))
    {
        state.emit_terminal_input(
            &resolved_session_id,
            typing_text.to_string(),
            TerminalInputKind::Typing,
        );
    }

    let written = session.write_to_ssh(&data).await;
    for mut event in input_events {
        event.status = if written.is_ok() {
            AgentActivityStatus::Succeeded
        } else {
            AgentActivityStatus::Failed
        };
        event.timestamp = chrono::Utc::now().timestamp_millis();
        if written.is_ok() {
            state.emit_terminal_input(
                &resolved_session_id,
                event.summary.clone(),
                TerminalInputKind::Input,
            );
        }
        if let Err(error) = state.emit_activity(event) {
            log::error!("Terminal input completion audit failed: {error}");
        }
    }
    if let Err(error) = written {
        state.agent_input_tracker.restore(tracker_checkpoint).await;
        return Err(format!("Failed to send terminal input: {}", error));
    }

    Ok(format!(
        "Sent {} byte(s) to session '{}'",
        data.len(),
        session_id
    ))
}

fn named_key_bytes(key: &str) -> Result<&'static [u8], String> {
    match key.to_ascii_lowercase().as_str() {
        "enter" => Ok(b"\r"),
        "tab" => Ok(b"\t"),
        "escape" | "esc" => Ok(b"\x1b"),
        "backspace" => Ok(b"\x7f"),
        "ctrl-c" => Ok(b"\x03"),
        "ctrl-d" => Ok(b"\x04"),
        "ctrl-z" => Ok(b"\x1a"),
        "up" => Ok(b"\x1b[A"),
        "down" => Ok(b"\x1b[B"),
        "right" => Ok(b"\x1b[C"),
        "left" => Ok(b"\x1b[D"),
        _ => Err(format!("Unsupported named key: {}", key)),
    }
}

fn sudo_password(
    database: &Database,
    server_name: &str,
) -> Result<zeroize::Zeroizing<String>, String> {
    database
        .sudo_credential_get(server_name)
        .map_err(|error| format!("Failed to load configured sudo credentials: {error}"))?
        .map(zeroize::Zeroizing::new)
        .ok_or_else(|| format!("No sudo credential is configured for '{server_name}'."))
}

fn sudo_exec_command(command: &str) -> String {
    let script = format!("exec </dev/null; {command}");
    let quoted = format!("'{}'", script.replace('\'', "'\\''"));
    format!("sudo -S -p '' -- sh -c {quoted}")
}

fn sudo_command_result(output: String, exit_code: i32) -> Result<String, String> {
    if exit_code != 0 {
        let status = if exit_code < 0 {
            "unknown".to_string()
        } else {
            exit_code.to_string()
        };
        return Err(format!(
            "Remote command exited with status {status}: {}",
            output.chars().take(4096).collect::<String>()
        ));
    }
    Ok(output)
}

async fn tool_session_sudo(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(Value::as_str)
        .ok_or("Missing required field: session_id")?;
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .filter(|command| !command.trim().is_empty())
        .ok_or("Missing non-empty field: command")?;
    if command.contains('\0') {
        return Err("Command contains a NUL byte".to_string());
    }

    let session = resolve_session(state, session_id).await?;
    let password = sudo_password(&state.database, &session.server_name)?;
    let command = sudo_exec_command(command);
    let stdin = zeroize::Zeroizing::new(format!("{}\n", password.as_str()));
    let result = session
        .exec_command_with_stdin_result(&command, Some(stdin.as_str()))
        .await
        .map_err(|error| {
            let message = error.to_string();
            if message.contains("a terminal is required")
                || message.contains("password is required")
            {
                "Sudo refused non-interactive execution; no password was sent to the terminal."
                    .to_string()
            } else {
                message.replace(password.as_str(), "[sudo password redacted]")
            }
        })?;
    let output = result
        .output
        .replace(password.as_str(), "[sudo password redacted]");
    sudo_command_result(output, result.exit_code)
}

async fn tool_session_read(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(Value::as_str)
        .ok_or("Missing required field: session_id")?;
    let max_bytes = args
        .get("max_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(65_536)
        .clamp(1, 65_536) as usize;
    let session = resolve_session(state, session_id).await?;

    let output = session.replay_output().await.concat();
    let start = output.len().saturating_sub(max_bytes);
    Ok(String::from_utf8_lossy(&output[start..]).into_owned())
}

async fn tool_session_resize(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(Value::as_str)
        .ok_or("Missing required field: session_id")?;
    let cols = args
        .get("cols")
        .and_then(Value::as_u64)
        .ok_or("Missing required field: cols")? as u32;
    let rows = args
        .get("rows")
        .and_then(Value::as_u64)
        .ok_or("Missing required field: rows")? as u32;
    if cols == 0 || rows == 0 {
        return Err("cols and rows must be greater than zero".to_string());
    }

    let session = resolve_session(state, session_id).await?;
    session
        .resize_pty(cols, rows)
        .await
        .map_err(|error| format!("Failed to resize terminal: {}", error))?;
    Ok(format!(
        "Resized session '{}' to {}x{}",
        session_id, cols, rows
    ))
}

// === Command Execution Tool Implementation ===

async fn tool_exec(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let command = args
        .get("command")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: command")?;

    let timeout_ms = args
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(30000);

    let session = resolve_session(state, session_id).await?;
    let resolved_session_id = session.id.clone();

    // Surface out-of-band work in the shared terminal so the human collaborator
    // can see it too.
    state.emit_terminal_input(
        &resolved_session_id,
        command.to_string(),
        TerminalInputKind::Exec,
    );

    // Execute command via a dedicated exec channel (separate from the shell).
    // This opens a new SSH channel, runs the command, and captures stdout+stderr.
    let timeout_duration = tokio::time::Duration::from_millis(timeout_ms);
    let result = tokio::time::timeout(timeout_duration, session.exec_command(command))
        .await
        .map_err(|_| format!("Command timed out after {}ms", timeout_ms))?
        .map_err(|e| format!("Command execution failed: {}", e))?;

    Ok(result)
}

async fn tool_remote_rg(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let pattern = args
        .get("pattern")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: pattern")?;

    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
    let timeout_ms = args
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(30000);
    let max_results = args
        .get("max_results")
        .and_then(|v| v.as_u64())
        .unwrap_or(200) as usize;

    let globs = args
        .get("globs")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut options = RemoteSearchOptions::new(pattern, path);
    options.ignore_case = args
        .get("ignore_case")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    options.fixed_strings = args
        .get("fixed_strings")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    options.hidden = args
        .get("hidden")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    options.globs = globs;
    options.max_results = max_results;

    let command = build_remote_rg_command(&options);
    let session = resolve_session(state, session_id).await?;

    let timeout_duration = tokio::time::Duration::from_millis(timeout_ms);
    tokio::time::timeout(timeout_duration, session.exec_command(&command))
        .await
        .map_err(|_| format!("Command timed out after {}ms", timeout_ms))?
        .map_err(|e| format!("Command execution failed: {}", e))
}

// === SFTP Tool Implementations ===

/// Open a fresh SFTP session for the given session_id.
/// Returns (SftpSession, home_dir). The SFTP channel closes when dropped.
async fn open_sftp_for_session(
    state: &McpState,
    session_id: &str,
) -> Result<(russh_sftp::client::SftpSession, String), String> {
    let session = resolve_session(state, session_id).await?;

    let sftp = session
        .open_sftp_session()
        .await
        .map_err(|e| format!("Failed to open SFTP session: {}", e))?;

    let home_dir = sftp
        .canonicalize(".")
        .await
        .map_err(|e| format!("Failed to resolve home directory: {}", e))?;

    Ok((sftp, home_dir))
}

/// Format file size in human-readable form.
fn format_file_size(size: u64) -> String {
    if size < 1024 {
        format!("{}B", size)
    } else if size < 1024 * 1024 {
        format!("{:.1}K", size as f64 / 1024.0)
    } else if size < 1024 * 1024 * 1024 {
        format!("{:.1}M", size as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1}G", size as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

async fn tool_sftp_ls(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
    let show_hidden = args
        .get("show_hidden")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    let dir_entries = sftp
        .read_dir(&resolved_path)
        .await
        .map_err(|e| format!("Failed to list directory {}: {}", resolved_path, e))?;

    let mut text_lines: Vec<String> = Vec::new();
    text_lines.push(format!("Directory: {}", resolved_path));
    text_lines.push(String::new());

    // Collect entries for sorting
    struct EntryInfo {
        name: String,
        is_dir: bool,
        size: u64,
        permissions: String,
    }
    let mut entries: Vec<EntryInfo> = Vec::new();

    for entry in dir_entries {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        if !show_hidden && name.starts_with('.') {
            continue;
        }

        let file_type = entry.file_type();
        let is_directory = file_type.is_dir();
        let metadata = entry.metadata();
        let size = if is_directory { 0 } else { metadata.len() };
        let perms = metadata.permissions();
        let permissions = format!("{}{}", if is_directory { "d" } else { "-" }, perms);

        entries.push(EntryInfo {
            name,
            is_dir: is_directory,
            size,
            permissions,
        });
    }

    // Sort: directories first, then alphabetical
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    for entry in &entries {
        let size_str = if entry.is_dir {
            "-".to_string()
        } else {
            format_file_size(entry.size)
        };
        let type_indicator = if entry.is_dir { "/" } else { "" };
        text_lines.push(format!(
            "{} {:>8} {}{}",
            entry.permissions, size_str, entry.name, type_indicator
        ));
    }

    text_lines.push(String::new());
    text_lines.push(format!("Total: {} entries", entries.len()));

    Ok(text_lines.join("\n"))
}

async fn tool_sftp_upload(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let local_path = args
        .get("local_path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: local_path")?;

    let remote_path = args
        .get("remote_path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: remote_path")?;

    // Read local file
    let content = tokio::fs::read(local_path)
        .await
        .map_err(|e| format!("Failed to read local file '{}': {}", local_path, e))?;

    let file_size = content.len();

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_remote = resolve_remote_path(remote_path, &home_dir, &home_dir);
    let filename = std::path::Path::new(local_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("unknown")
        .to_string();
    let resolved_remote = resolve_remote_upload_path(&sftp, &resolved_remote, &filename).await;

    write_remote_file(&sftp, &resolved_remote, &content).await?;

    Ok(format!(
        "Uploaded '{}' -> '{}' ({} bytes)",
        local_path, resolved_remote, file_size
    ))
}

async fn tool_sftp_upload_directory(
    state: &McpState,
    args: &Value,
    mode: DirectoryTransferMode,
) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let local_path = args
        .get("local_path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: local_path")?;

    let remote_path = args
        .get("remote_path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: remote_path")?;

    let delete_extra = args
        .get("delete_extra")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let respect_gitignore = args.get("respect_gitignore").and_then(|v| v.as_bool());
    let excluded_paths = args.get("excluded_paths").and_then(|value| {
        value.as_array().map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect::<Vec<_>>()
        })
    });

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_remote = resolve_remote_path(remote_path, &home_dir, &home_dir);
    let options =
        effective_directory_transfer_options(excluded_paths, respect_gitignore, delete_extra);
    let summary = transfer_directory_to_sftp(
        &sftp,
        std::path::Path::new(local_path),
        &resolved_remote,
        mode,
        &options,
    )
    .await?;

    Ok(format!(
        "{} '{}' -> '{}' ({} uploaded, {} skipped, {} deleted, {} bytes)",
        if summary.mode == "sync" {
            "Synced"
        } else {
            "Uploaded"
        },
        summary.local_root,
        summary.remote_root,
        summary.uploaded_files,
        summary.skipped_files,
        summary.deleted_entries,
        summary.transferred_bytes
    ))
}

/// Local directories an automated download may write into: the user's
/// Downloads folder and zxySSH's own data directory. Anything else
/// (dotfiles, LaunchAgents, crontabs, /etc) is rejected.
fn allowed_download_roots() -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if let Some(downloads) =
        directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(ToOwned::to_owned))
    {
        roots.push(downloads);
    }
    if let Some(data_dir) = directories::BaseDirs::new().map(|dirs| dirs.data_dir().to_path_buf()) {
        // Mirrors platform::app_data's bundle identifier directory (cfg'd out on mobile targets).
        roots.push(data_dir.join("com.zxyssh.desktop"));
    }
    roots
}

/// Validate and normalize a remote-influenced local download target.
///
/// Rejects explicit `..` traversal and any path outside the download
/// allowlist. Callers must re-check with
/// [`ensure_parent_within_allowlist`] after creating parent directories so
/// symlinked components cannot bypass the lexical check.
pub(crate) fn confine_download_target(local_path: &str) -> Result<std::path::PathBuf, String> {
    use std::path::{Component, Path};

    let requested = Path::new(local_path);
    if requested.as_os_str().is_empty() {
        return Err("Local download path is empty".to_string());
    }
    if requested
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "Rejected local download path '{}': '..' traversal is not allowed",
            local_path
        ));
    }

    let absolute = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        let cwd = std::env::current_dir()
            .map_err(|e| format!("Failed to resolve relative download path: {}", e))?;
        cwd.join(requested)
    };

    // Lexically normalize (`.` and `..`) without touching the filesystem.
    let mut normalized = std::path::PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            component => normalized.push(component.as_os_str()),
        }
    }

    let roots = allowed_download_roots();
    if !roots.iter().any(|root| normalized.starts_with(root)) {
        let allowed = roots
            .iter()
            .map(|root| root.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "Rejected local download path '{}': downloads are limited to the Downloads folder and the zxySSH data directory (allowed: {})",
            local_path, allowed
        ));
    }

    Ok(normalized)
}

/// Re-validate the (now existing) parent of a download target against the
/// allowlist using canonicalized paths, closing the symlink escape hatch.
pub(crate) fn ensure_parent_within_allowlist(target: &std::path::Path) -> Result<(), String> {
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| {
            format!(
                "Download path '{}' has no parent directory",
                target.display()
            )
        })?;
    let canonical_parent = parent.canonicalize().map_err(|e| {
        format!(
            "Failed to resolve download directory {}: {}",
            parent.display(),
            e
        )
    })?;
    let mut canonical_roots = allowed_download_roots()
        .into_iter()
        .filter_map(|root| root.canonicalize().ok());
    if !canonical_roots.any(|root| canonical_parent.starts_with(root)) {
        return Err(format!(
            "Rejected local download path '{}': resolves outside the allowed download directories",
            target.display()
        ));
    }
    Ok(())
}

async fn tool_sftp_download(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let remote_path = args
        .get("remote_path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: remote_path")?;

    let local_path = args
        .get("local_path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: local_path")?;

    // The local target is remote-influenced; confine it to benign directories
    // so downloaded content cannot be planted over dotfiles or service configs.
    let target = confine_download_target(local_path)?;

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_remote = resolve_remote_path(remote_path, &home_dir, &home_dir);

    let content = sftp
        .read(&resolved_remote)
        .await
        .map_err(|e| format!("Failed to read remote file '{}': {}", resolved_remote, e))?;

    let file_size = content.len();

    // Ensure parent directory exists locally
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("Failed to create local directory: {}", e))?;
        }
    }
    // Re-validate against the canonicalized parent so symlinked path
    // components cannot bypass the allowlist.
    ensure_parent_within_allowlist(&target)?;

    tokio::fs::write(&target, &content)
        .await
        .map_err(|e| format!("Failed to write local file '{}': {}", target.display(), e))?;

    Ok(format!(
        "Downloaded '{}' -> '{}' ({} bytes)",
        resolved_remote,
        target.display(),
        file_size
    ))
}

async fn tool_sftp_mkdir(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let recursive = args
        .get("recursive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    if recursive {
        sftp_mkdir_recursive(&sftp, &resolved_path).await?;
    } else {
        sftp.create_dir(&resolved_path)
            .await
            .map_err(|e| format!("Failed to create directory '{}': {}", resolved_path, e))?;
    }

    Ok(format!("Created directory '{}'", resolved_path))
}

async fn tool_sftp_rm(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let recursive = args
        .get("recursive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    sftp_delete_path(&sftp, &resolved_path, recursive).await?;
    Ok(format!("Removed '{}'", resolved_path))
}

async fn tool_sftp_mv(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let source = args
        .get("source")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: source")?;

    let destination = args
        .get("destination")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: destination")?;

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_source = resolve_remote_path(source, &home_dir, &home_dir);
    let resolved_dest = resolve_remote_path(destination, &home_dir, &home_dir);

    sftp.rename(&resolved_source, &resolved_dest)
        .await
        .map_err(|e| {
            format!(
                "Failed to move '{}' to '{}': {}",
                resolved_source, resolved_dest, e
            )
        })?;

    Ok(format!(
        "Moved '{}' -> '{}'",
        resolved_source, resolved_dest
    ))
}

async fn tool_sftp_read(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let max_bytes = args
        .get("max_bytes")
        .and_then(|v| v.as_u64())
        .unwrap_or(1_048_576) as usize; // 1MB default

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    let content = sftp
        .read(&resolved_path)
        .await
        .map_err(|e| format!("Failed to read '{}': {}", resolved_path, e))?;

    render_remote_text(&resolved_path, content, max_bytes)
}

/// Render bytes read from a remote file as text.
///
/// The whole payload is validated before any truncation happens: cutting first
/// would hand an Agent replacement characters from a binary file, which it could
/// then write back through `sftp_write` and silently corrupt.
fn render_remote_text(path: &str, content: Vec<u8>, max_bytes: usize) -> Result<String, String> {
    let text = String::from_utf8(content).map_err(|_| {
        format!(
            "File '{}' contains non-UTF-8 binary content. sftp_read carries text only. \
             Binary content needs sftp_download/sftp_upload, which are not available to paired Agents \
             because those tools read and write the service host's own disk; from a terminal use \
             file, sha256sum or head -c | xxd to inspect the file.",
            path
        )
    })?;

    if text.len() <= max_bytes {
        return Ok(text);
    }

    // Back off to a character boundary so the cut cannot split a codepoint.
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    Ok(format!(
        "[Truncated: showing {}/{} bytes]\n{}",
        end,
        text.len(),
        &text[..end]
    ))
}

async fn tool_sftp_write(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let content = args
        .get("content")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: content")?;

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    write_remote_file(&sftp, &resolved_path, content.as_bytes()).await?;

    Ok(format!(
        "Written {} bytes to '{}'",
        content.len(),
        resolved_path
    ))
}

/// Write arbitrary bytes to the target host. Content arrives base64-encoded in
/// this request, is checked against the caller's digest before anything is
/// written, and lands through a verified temporary file, so a failed transfer
/// cannot leave a partial artifact where the next command will pick it up.
async fn tool_sftp_put_bytes(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let data_base64 = args
        .get("data_base64")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: data_base64")?;

    let sha256 = args
        .get("sha256")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: sha256")?;

    let mode = args
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("overwrite");
    let overwrite = match mode {
        "overwrite" => true,
        "create_new" => false,
        other => {
            return Err(format!(
                "Unknown mode '{}'; expected overwrite or create_new",
                other
            ))
        }
    };

    let bytes = decode_payload(data_base64, sha256)?;
    let digest = sha256_hex(&bytes);

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);
    let temp_suffix = Uuid::new_v4().simple().to_string();

    write_verified_remote_file(
        &sftp,
        &resolved_path,
        &bytes,
        &digest,
        overwrite,
        &temp_suffix,
    )
    .await?;

    Ok(format!(
        "Wrote {} bytes to '{}' (sha256 {}, mode {}, verified by read-back)",
        bytes.len(),
        resolved_path,
        digest,
        mode
    ))
}

/// Read a byte range of a remote file as base64. Unlike `sftp_read` this carries
/// any content type, and paging with `offset` covers files larger than one call.
async fn tool_sftp_get_bytes(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let offset = args
        .get("offset")
        .and_then(|v| v.as_u64())
        .unwrap_or_default();
    let length = clamp_range(args.get("length").and_then(|v| v.as_u64()));

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    let (bytes, total) = read_remote_range(&sftp, &resolved_path, offset, length).await?;

    Ok(json!({
        "path": resolved_path,
        "offset": offset,
        "length": bytes.len(),
        "total_bytes": total,
        "eof": offset.saturating_add(bytes.len() as u64) >= total,
        "encoding": "base64",
        "sha256": sha256_hex(&bytes),
        "data_base64": STANDARD.encode(&bytes),
    })
    .to_string())
}

async fn tool_add_file(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let content = args
        .get("content")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: content")?;

    let overwrite = args
        .get("overwrite")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let parents = args
        .get("parents")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    write_remote_file_with_options(
        &sftp,
        &resolved_path,
        content.as_bytes(),
        WriteRemoteFileOptions {
            create_parent_dirs: parents,
            overwrite,
        },
    )
    .await?;

    Ok(format!(
        "Added {} bytes to '{}'",
        content.len(),
        resolved_path
    ))
}

async fn tool_edit_file(state: &McpState, args: &Value) -> Result<String, String> {
    let session_id = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: session_id")?;

    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("Missing required field: path")?;

    let content = args.get("content").and_then(|v| v.as_str());
    let old_text = args.get("old_text").and_then(|v| v.as_str());
    let new_text = args.get("new_text").and_then(|v| v.as_str());
    let replace_all = args
        .get("replace_all")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let replace_mode = old_text.is_some() || new_text.is_some();
    if content.is_some() && replace_mode {
        return Err("Use either content or old_text/new_text, not both".to_string());
    }

    let (sftp, home_dir) = open_sftp_for_session(state, session_id).await?;
    let resolved_path = resolve_remote_path(path, &home_dir, &home_dir);

    let metadata = sftp
        .metadata(&resolved_path)
        .await
        .map_err(|e| format!("Remote file does not exist '{}': {}", resolved_path, e))?;
    if metadata.is_dir() {
        return Err(format!(
            "Remote path is a directory, not a file: {}",
            resolved_path
        ));
    }

    if let Some(content) = content {
        write_remote_file(&sftp, &resolved_path, content.as_bytes()).await?;
        return Ok(format!(
            "Edited '{}' ({} bytes)",
            resolved_path,
            content.len()
        ));
    }

    let old_text = old_text.ok_or("Missing content or old_text/new_text")?;
    let new_text = new_text.ok_or("Missing required field: new_text")?;

    const MAX_EDIT_BYTES: u64 = 10 * 1024 * 1024;
    if metadata.len() > MAX_EDIT_BYTES {
        return Err(format!(
            "Refusing to edit '{}' because it is {} bytes (max: {} bytes)",
            resolved_path,
            metadata.len(),
            MAX_EDIT_BYTES
        ));
    }

    let bytes = sftp
        .read(&resolved_path)
        .await
        .map_err(|e| format!("Failed to read '{}': {}", resolved_path, e))?;
    let current = String::from_utf8(bytes).map_err(|_| {
        format!(
            "File '{}' contains non-UTF-8 binary content. Use sftp_download/upload instead.",
            resolved_path
        )
    })?;

    let (updated, replacements) = replace_text(&current, old_text, new_text, replace_all)?;
    write_remote_file(&sftp, &resolved_path, updated.as_bytes()).await?;

    Ok(format!(
        "Edited '{}' ({} replacement(s))",
        resolved_path, replacements
    ))
}

fn replace_text(
    content: &str,
    old_text: &str,
    new_text: &str,
    replace_all: bool,
) -> Result<(String, usize), String> {
    if old_text.is_empty() {
        return Err("old_text cannot be empty".to_string());
    }

    if replace_all {
        let replacements = content.matches(old_text).count();
        if replacements == 0 {
            return Err("old_text was not found".to_string());
        }
        return Ok((content.replace(old_text, new_text), replacements));
    }

    let Some(index) = content.find(old_text) else {
        return Err("old_text was not found".to_string());
    };

    let mut updated = String::with_capacity(content.len() - old_text.len() + new_text.len());
    updated.push_str(&content[..index]);
    updated.push_str(new_text);
    updated.push_str(&content[index + old_text.len()..]);
    Ok((updated, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use std::time::Duration;
    use tower::ServiceExt;

    fn protected_health_router(token: &str) -> Router {
        Router::new()
            .route("/health", get(handle_health))
            .layer(middleware::from_fn_with_state(
                Arc::new(token.to_string()),
                require_bearer_token,
            ))
    }

    #[test]
    fn sudo_requires_a_saved_site_credential() {
        let temp = tempfile::tempdir().unwrap();
        let database = Database::new_at(temp.path().join("sudo.db")).unwrap();

        assert!(sudo_password(&database, "missing").is_err());
    }

    #[test]
    fn sudo_password_works_without_a_command_policy() {
        let temp = tempfile::tempdir().unwrap();
        let database = Database::new_at(temp.path().join("sudo.db")).unwrap();
        database
            .sudo_credential_save("site", "sudo-secret")
            .unwrap();

        let password = sudo_password(&database, "site").unwrap();

        assert_eq!(password.as_str(), "sudo-secret");
    }

    #[test]
    fn sudo_exec_command_quotes_the_requested_script() {
        let command = "printf '%s' \"$HOME\"; whoami";
        let expected = format!(
            "sudo -S -p '' -- sh -c '{}'",
            format!("exec </dev/null; {command}").replace('\'', "'\\''")
        );
        assert_eq!(sudo_exec_command(command), expected);
    }

    #[test]
    fn sudo_stdin_contains_only_the_saved_password() {
        let temp = tempfile::tempdir().unwrap();
        let database = Database::new_at(temp.path().join("sudo.db")).unwrap();
        database
            .sudo_credential_save("site", "sudo-secret")
            .unwrap();

        let password = sudo_password(&database, "site").unwrap();
        let stdin = zeroize::Zeroizing::new(format!("{}\n", password.as_str()));

        assert_eq!(stdin.as_str(), "sudo-secret\n");
    }

    #[test]
    fn sudo_command_result_rejects_unknown_exit_status() {
        assert!(sudo_command_result("done".to_string(), -1)
            .unwrap_err()
            .contains("status unknown"));
    }

    #[test]
    fn sudo_command_result_rejects_nonzero_exit_status() {
        assert!(sudo_command_result("failed".to_string(), 7)
            .unwrap_err()
            .contains("status 7"));
    }

    #[test]
    fn sudo_command_result_accepts_zero_exit_status() {
        assert_eq!(sudo_command_result("done".to_string(), 0).unwrap(), "done");
    }

    #[test]
    fn sftp_read_refuses_binary_whatever_its_size() {
        // Both branches used to differ: a binary file within max_bytes errored,
        // a larger one returned lossy text the Agent could write back corrupted.
        let binary = vec![0x7f, 0x45, 0x4c, 0x46, 0xff, 0xfe];
        for max_bytes in [1024, 2] {
            let error = render_remote_text("/bin/true", binary.clone(), max_bytes)
                .expect_err("binary must not be returned as text");
            assert!(
                error.contains("non-UTF-8 binary content"),
                "unexpected error: {error}"
            );
            assert!(error.contains("/bin/true"));
            assert!(!error.contains('\u{fffd}'), "binary leaked into the error");
        }
    }

    #[test]
    fn sftp_read_truncation_reports_the_boundary_it_actually_used() {
        let text = "abcdefg".to_string();
        let shown = render_remote_text("/x", text.into_bytes(), 4).unwrap();
        assert!(
            shown.starts_with("[Truncated: showing 4/7 bytes]\nabcd"),
            "unexpected result: {shown}"
        );

        // Exact fit and a short file are returned whole, with no prefix.
        assert_eq!(
            render_remote_text("/x", b"abcd".to_vec(), 4).unwrap(),
            "abcd"
        );
    }

    #[test]
    fn sftp_read_truncation_never_splits_a_multibyte_character() {
        // "日" is three bytes, so a 4-byte cap lands inside the second one.
        let text = "日本語".to_string();
        let shown = render_remote_text("/x", text.into_bytes(), 4).unwrap();
        assert!(
            shown.starts_with("[Truncated: showing 3/9 bytes]\n日"),
            "unexpected result: {shown}"
        );
        assert!(!shown.contains('\u{fffd}'));
    }

    #[test]
    fn test_jsonrpc_response_success() {
        let response = JsonRpcResponse::success(Some(json!(1)), json!({"result": "ok"}));
        assert_eq!(response.jsonrpc, "2.0");
        assert!(response.result.is_some());
        assert!(response.error.is_none());
    }

    #[test]
    fn test_jsonrpc_response_error() {
        let response = JsonRpcResponse::error(
            Some(json!(1)),
            METHOD_NOT_FOUND,
            "Method not found".to_string(),
            None,
        );
        assert_eq!(response.jsonrpc, "2.0");
        assert!(response.result.is_none());
        assert!(response.error.is_some());
        assert_eq!(response.error.as_ref().unwrap().code, METHOD_NOT_FOUND);
    }

    #[tokio::test]
    async fn test_handle_initialize() {
        let result = handle_initialize(None).await.unwrap();
        assert_eq!(result["protocolVersion"], MCP_PROTOCOL_VERSION);
        assert!(result["capabilities"]["tools"].is_object());
        assert_eq!(result["serverInfo"]["name"], SERVER_NAME);
    }

    #[tokio::test]
    async fn test_handle_tools_list() {
        let result = handle_tools_list(None).await.unwrap();
        assert!(result["tools"].is_array());
        let tools = result["tools"].as_array().unwrap();
        assert!(!tools.is_empty());
    }

    #[tokio::test]
    async fn gateway_rejects_missing_bearer_token() {
        let response = protected_health_router("secret")
            .oneshot(HttpRequest::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn gateway_rejects_wrong_bearer_token() {
        let response = protected_health_router("secret")
            .oneshot(
                HttpRequest::get("/health")
                    .header(header::AUTHORIZATION, "Bearer incorrect")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn gateway_accepts_matching_bearer_token_without_caching() {
        let response = protected_health_router("secret")
            .oneshot(
                HttpRequest::get("/health")
                    .header(header::AUTHORIZATION, "Bearer secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }

    #[tokio::test]
    async fn gateway_tool_call_emits_started_and_succeeded_activity() {
        let temp = tempfile::tempdir().unwrap();
        let database = Arc::new(Database::new_at(temp.path().join("gateway.db")).unwrap());
        let session_manager = Arc::new(SessionManager::new(database.clone()));
        let (activity_tx, activity_rx) = std::sync::mpsc::channel();
        let emitter = Arc::new(move |event| {
            activity_tx.send(event).unwrap();
        });
        let app = McpServer::new(database, session_manager)
            .with_activity_emitter(emitter)
            .router("secret".to_string());
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "session_list",
                "arguments": {}
            }
        });

        let response = app
            .oneshot(
                HttpRequest::post("/mcp")
                    .header(header::AUTHORIZATION, "Bearer secret")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(request.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let started = activity_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let completed = activity_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(started.id, completed.id);
        assert_eq!(started.tool, "session_list");
        assert_eq!(started.status, AgentActivityStatus::Started);
        assert_eq!(completed.status, AgentActivityStatus::Succeeded);
    }

    #[tokio::test]
    async fn stdio_and_http_share_durable_activity_without_truncating_commands() {
        let temp = tempfile::tempdir().unwrap();
        let database = Arc::new(Database::new_at(temp.path().join("stdio.db")).unwrap());
        let manager = Arc::new(SessionManager::new(database.clone()));
        let state = McpState::new(database.clone(), manager);
        let catalog = execute_tool_public(&state, "server_list", &json!({}), None)
            .await
            .unwrap();
        assert!(serde_json::from_str::<Vec<Value>>(&catalog)
            .unwrap()
            .is_empty());
        let command = format!("printf '{}'\nwhoami", "界".repeat(500));
        assert_eq!(
            activity_summary("exec", &json!({"command":command})),
            command
        );
        assert!(execute_tool_public(
            &state,
            "exec",
            &json!({"session_id":"absent","command":command}),
            None
        )
        .await
        .is_err());
        let events = database.agent_activity_list(Some(0), None, 100).unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].event.status, AgentActivityStatus::Started);
        assert_eq!(events[1].event.status, AgentActivityStatus::Succeeded);
        assert_eq!(events[2].event.summary, command);
        assert_eq!(events[3].event.status, AgentActivityStatus::Failed);
        assert_eq!(events[2].event.id, events[3].event.id);
        assert!(!activity_summary(
            "session_send_input",
            &json!({"data":"private-input","sensitive":true})
        )
        .contains("private-input"));
    }

    #[test]
    fn short_ids_expand_only_when_the_default_prefix_is_ambiguous() {
        let ids = [
            "abcdef01-0000-0000-0000-000000000001",
            "abcdef02-0000-0000-0000-000000000002",
            "12345678-0000-0000-0000-000000000003",
        ];
        assert_eq!(unique_short_id(ids[0], &ids), "abcdef01");
        assert_eq!(unique_short_id(ids[2], &ids), "12345678");

        let ambiguous = [
            "abcdef01-0000-0000-0000-000000000001",
            "abcdef01-0000-0000-0000-000000000002",
        ];
        assert_ne!(unique_short_id(ambiguous[0], &ambiguous), "abcdef01");
    }

    #[test]
    fn download_target_rejects_traversal_and_outside_paths() {
        // Explicit `..` traversal is rejected outright, even when it would
        // stay inside an allowed root.
        assert!(confine_download_target("../plant.sh").is_err());
        assert!(confine_download_target("downloads/sub/../plant.sh").is_err());
        assert!(confine_download_target("").is_err());

        // Arbitrary absolute paths outside the allowlist are rejected.
        assert!(confine_download_target("/tmp/zxyssh-plant.sh").is_err());
        assert!(confine_download_target("/etc/cron.d/evil").is_err());
    }

    #[test]
    fn download_target_allows_only_listed_roots() {
        let roots = allowed_download_roots();
        let Some(downloads) = roots.iter().find(|root| root.file_name().is_some()) else {
            return; // No usable roots in this environment; rejection paths covered above.
        };

        let target =
            confine_download_target(&downloads.join("recording.txt").display().to_string())
                .expect("path inside an allowed root must be accepted");
        assert_eq!(target, downloads.join("recording.txt"));
    }

    #[test]
    fn download_target_allowlist_parent_check_rejects_escapes() {
        // A canonical parent outside the allowlist must be rejected even when
        // the lexical check was satisfied (simulates a symlink escape).
        assert!(ensure_parent_within_allowlist(std::path::Path::new("/tmp")).is_err());
    }
}
