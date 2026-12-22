//! rdil for Zed: starts a language server for .dil, .req, .qry and .nav files: `rdilc --lsp`
//! for an rdil project, `dilc --lsp` for a DIL one (DECISIONS.md D75, the nearest build
//! file). Zed starts a language server per worktree, not per file, so the worktree's own
//! build file decides: a `Cargo.toml` that names rdil is rdilc's, a `CMakeLists.txt` is
//! dilc's. A setting overrides it, for a folder that holds both (this repository's root):
//!
//! ```json
//! "lsp": { "dil-lsp": { "settings": { "server": "rdilc", "rdilc": "<path>", "dilc": "<path>" } } }
//! ```
//!
//! `lsp.dil-lsp.binary.path` names one binary outright. Failing all of that, `rdilc` or
//! `dilc` on PATH. zed/install.ps1 writes the paths.
//!
//! Everything else (highlighting, outline, brackets, indentation, Rust inside native
//! blocks, SQL in queries) is queries and grammars under languages/.
//!
//! It also gives Zed's debugger an adapter, "rdil": debugger/dap's rdil-dap, which runs
//! lldb-dap and shows .dil lines (D75). A `.zed/debug.json` scenario names it with lldb-dap's
//! launch/attach fields (`program`, `cwd`, `args`), and `dilmaps` when the maps are not
//! beside the program's build; zed/install.ps1 writes one per rdil app it finds built.

use zed_extension_api::{
    self as zed, settings::LspSettings, DebugAdapterBinary, DebugConfig, DebugRequest, DebugScenario, DebugTaskDefinition, LanguageServerId, Result,
    StartDebuggingRequestArguments, StartDebuggingRequestArgumentsRequest,
};

struct RdilExtension;

/// Which compiler the worktree is written for, from its build files.
fn server_for(worktree: &zed::Worktree, settings: Option<&zed::serde_json::Value>) -> &'static str {
    if let Some(s) = settings.and_then(|s| s.get("server")).and_then(|s| s.as_str()) {
        return if s == "dilc" { "dilc" } else { "rdilc" };
    }
    if worktree.read_text_file("Cargo.toml").is_ok_and(|t| t.contains("rdil")) {
        return "rdilc";
    }
    if worktree.read_text_file("CMakeLists.txt").is_ok() {
        return "dilc";
    }
    "rdilc"
}

impl zed::Extension for RdilExtension {
    fn new() -> Self {
        RdilExtension
    }

    fn language_server_command(&mut self, language_server_id: &LanguageServerId, worktree: &zed::Worktree) -> Result<zed::Command> {
        let lsp = LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok();
        let (binary, settings) = match lsp {
            Some(s) => (s.binary, s.settings),
            None => (None, None),
        };
        let which = server_for(worktree, settings.as_ref());
        let command = binary
            .as_ref()
            .and_then(|b| b.path.clone())
            .or_else(|| settings.as_ref().and_then(|s| s.get(which)).and_then(|p| p.as_str()).map(str::to_string))
            .or_else(|| worktree.which(which))
            .ok_or_else(|| {
                format!(
                    "{which} was not found. Run zed/install.ps1 (it writes the paths into .zed/settings.json), \
                     or put {which} on PATH."
                )
            })?;
        let args = binary.and_then(|b| b.arguments).unwrap_or_else(|| vec!["--lsp".to_string()]);
        Ok(zed::Command { command, args, env: worktree.shell_env() })
    }

    fn get_dap_binary(&mut self, _adapter: String, config: DebugTaskDefinition, path: Option<String>, worktree: &zed::Worktree) -> Result<DebugAdapterBinary, String> {
        self.dap_binary(config, path, worktree)
    }

    fn dap_request_kind(&mut self, _adapter: String, config: zed::serde_json::Value) -> Result<StartDebuggingRequestArgumentsRequest, String> {
        Self::kind(&config)
    }

    fn dap_config_to_scenario(&mut self, config: DebugConfig) -> Result<DebugScenario, String> {
        self.scenario(config)
    }

    // `lsp.dil-lsp.initialization_options`, handed to the server as is: style, requests,
    // queries, argbColors, regex, controls.
    fn language_server_initialization_options(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        Ok(LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok().and_then(|s| s.initialization_options))
    }
}

impl RdilExtension {
    fn rdil_dap(worktree: &zed::Worktree, given: Option<String>) -> Result<String> {
        if let Some(p) = given {
            return Ok(p);
        }
        let lsp = LspSettings::for_worktree("dil-lsp", worktree).ok().and_then(|s| s.settings);
        lsp.as_ref()
            .and_then(|s| s.get("rdilDap"))
            .and_then(|p| p.as_str())
            .map(str::to_string)
            .or_else(|| worktree.which("rdil-dap"))
            .ok_or_else(|| "rdil-dap was not found: cargo build -p rdil-dap in rdil's folder, then run zed/install.ps1".to_string())
    }
}

impl RdilExtension {
    fn kind(config: &zed::serde_json::Value) -> Result<StartDebuggingRequestArgumentsRequest> {
        match config.get("request").and_then(|r| r.as_str()) {
            Some("launch") => Ok(StartDebuggingRequestArgumentsRequest::Launch),
            Some("attach") => Ok(StartDebuggingRequestArgumentsRequest::Attach),
            _ => Err("an rdil debug scenario says \"request\": \"launch\" or \"attach\"".to_string()),
        }
    }
}

impl RdilExtension {
    fn dap_binary(&mut self, config: DebugTaskDefinition, path: Option<String>, worktree: &zed::Worktree) -> Result<DebugAdapterBinary> {
        let command = Self::rdil_dap(worktree, path)?;
        let value: zed::serde_json::Value = zed::serde_json::from_str(&config.config).map_err(|e| e.to_string())?;
        let request = Self::kind(&value)?;
        Ok(DebugAdapterBinary {
            command: Some(command),
            arguments: Vec::new(),
            envs: worktree.shell_env(),
            cwd: Some(worktree.root_path()),
            connection: None,
            request_args: StartDebuggingRequestArguments { configuration: config.config, request },
        })
    }

    fn scenario(&mut self, config: DebugConfig) -> Result<DebugScenario> {
        let body = match config.request {
            DebugRequest::Launch(l) => zed::serde_json::json!({
                "request": "launch",
                "program": l.program,
                "cwd": l.cwd,
                "args": l.args,
                "stopOnEntry": config.stop_on_entry.unwrap_or(false),
            }),
            DebugRequest::Attach(a) => zed::serde_json::json!({ "request": "attach", "pid": a.process_id }),
        };
        Ok(DebugScenario { label: config.label, adapter: config.adapter, build: None, config: body.to_string(), tcp_connection: None })
    }
}

zed::register_extension!(RdilExtension);
