use std::sync::{Arc, Mutex, OnceLock};

use rune_script::alloc::limit;
use rune_script::ast::Spanned;
use rune_script::diagnostics::{Diagnostic, FatalDiagnosticKind};
use rune_script::modules::capture_io::CaptureIo;
use rune_script::runtime::{RuntimeContext, budget};
use rune_script::{Context, Diagnostics, Options, Source, Sources, Unit, Vm};
use shell_widget_ir::{WidgetCompileError, WidgetManifest};

use crate::dsl::install_ui_dsl_module;
use crate::host::context::enter_fallback_log;
use crate::host::log::install_shared_log_and_io_modules;
use crate::host::{
    HostExecSlot, HostLogBuffer, install_action_modules, install_clipboard_module,
    install_compute_module, install_config_module, install_i18n_module, install_market_module,
    install_net_module, install_photos_module, install_storage_module, install_telemetry_modules,
    install_translate_module, install_weather_module,
};
use crate::manifest::decode_manifest_value;

const MANIFEST_OP_BUDGET: usize = 50_000;
const MANIFEST_HEAP_LIMIT_BYTES: usize = 1024 * 1024;

struct SharedSandboxContext {
    context: Context,
    runtime: Arc<RuntimeContext>,
    fallback_exec_slot: HostExecSlot,
}

static SHARED_SANDBOX: OnceLock<Result<SharedSandboxContext, String>> = OnceLock::new();

fn shared_sandbox() -> Result<&'static SharedSandboxContext, String> {
    match SHARED_SANDBOX.get_or_init(build_shared_sandbox_context) {
        Ok(shared) => Ok(shared),
        Err(msg) => Err(msg.clone()),
    }
}

/// Compiled widget bytecode + bound sandbox context ready for fast per-tick VM reuse.
pub struct CompiledWidget {
    pub script_name: String,
    pub source_text: String,
    pub unit: Arc<Unit>,
    pub sources: Arc<Sources>,
    pub runtime: Arc<RuntimeContext>,
    pub exec_slot: HostExecSlot,
    pub capture_io: Option<CaptureIo>,
    pub manifest: Arc<WidgetManifest>,
    pub has_on_action: bool,
    pub debug_info_enabled: bool,
}

/// Compiles a `.rn` widget script inside the shared isolated sandbox Context (zero fs/process/tokio)
/// and extracts structured [`WidgetCompileError`] line/col diagnostics + source snippets on failure.
pub fn compile_widget_source(
    script_name: &str,
    fallback_id: &str,
    source_text: &str,
    dev_mode: bool,
    log_buf: Option<&HostLogBuffer>,
) -> Result<CompiledWidget, Vec<WidgetCompileError>> {
    let shared = shared_sandbox()
        .map_err(|msg| vec![fallback_compile_err(script_name, source_text, msg)])?;

    let mut sources = Sources::new();
    let src = Source::new(script_name, source_text)
        .map_err(|e| vec![fallback_compile_err(script_name, source_text, e.to_string())])?;
    sources
        .insert(src)
        .map_err(|e| vec![fallback_compile_err(script_name, source_text, e.to_string())])?;

    let debug_info_enabled = dev_mode;
    let mut options = Options::default();
    options.debug_info(debug_info_enabled);

    let mut diagnostics = Diagnostics::new();
    let unit = rune_script::prepare(&mut sources)
        .with_context(&shared.context)
        .with_options(&options)
        .with_diagnostics(&mut diagnostics)
        .build()
        .map_err(|_| extract_compile_errors(&diagnostics, &sources, script_name, source_text))?;

    let unit = Arc::new(unit);
    let runtime = Arc::clone(&shared.runtime);

    let manifest = eval_manifest(&unit, &runtime, fallback_id, log_buf)
        .map_err(|msg| vec![fallback_compile_err(script_name, source_text, msg)])?;
    let has_on_action = Vm::new(Arc::clone(&runtime), Arc::clone(&unit))
        .lookup_function(["on_action"])
        .is_ok();

    Ok(CompiledWidget {
        script_name: script_name.to_string(),
        source_text: if dev_mode { source_text.to_owned() } else { String::new() },
        unit,
        sources: Arc::new(if dev_mode { sources } else { Sources::new() }),
        runtime,
        exec_slot: Arc::clone(&shared.fallback_exec_slot),
        capture_io: dev_mode.then(CaptureIo::new),
        manifest: Arc::new(manifest),
        has_on_action,
        debug_info_enabled,
    })
}

fn build_shared_sandbox_context() -> Result<SharedSandboxContext, String> {
    let exec_slot: HostExecSlot = Arc::new(Mutex::new(None));
    let mut ctx = Context::with_config(false).map_err(|e| e.to_string())?;
    ctx.install(rune_script_modules::json::module(false).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    ctx.install(rune_script_modules::toml::module(false).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    ctx.install(rune_script_modules::base64::module(false).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    ctx.install(rune_script_modules::rand::module(false).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    install_shared_log_and_io_modules(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_telemetry_modules(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_action_modules(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_clipboard_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_net_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_weather_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_translate_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_market_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_config_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_storage_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_compute_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_i18n_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_photos_module(&mut ctx, exec_slot.clone()).map_err(|e| e.to_string())?;
    install_ui_dsl_module(&mut ctx).map_err(|e| e.to_string())?;

    let runtime = Arc::new(ctx.runtime().map_err(|e| e.to_string())?);
    Ok(SharedSandboxContext {
        context: ctx,
        runtime,
        fallback_exec_slot: exec_slot,
    })
}

fn eval_manifest(
    unit: &Arc<Unit>,
    runtime: &Arc<RuntimeContext>,
    fallback_id: &str,
    log_buf: Option<&HostLogBuffer>,
) -> Result<WidgetManifest, String> {
    let _log_guard = enter_fallback_log(log_buf.cloned());
    let call_res = budget::with(
        MANIFEST_OP_BUDGET,
        limit::with(MANIFEST_HEAP_LIMIT_BYTES, || {
            let mut vm = Vm::new(Arc::clone(runtime), Arc::clone(unit));
            vm.call(["manifest"], ())
        }),
    )
    .call();

    let val = call_res.map_err(|e| format!("manifest() execution failed: {e}"))?;
    decode_manifest_value(val, fallback_id, log_buf)
}

fn extract_compile_errors(
    diagnostics: &Diagnostics,
    sources: &Sources,
    script_name: &str,
    source_text: &str,
) -> Vec<WidgetCompileError> {
    let mut out = Vec::new();
    for diag in diagnostics.diagnostics() {
        let Diagnostic::Fatal(fatal) = diag else {
            continue;
        };
        let (line, col) = match fatal.kind() {
            FatalDiagnosticKind::CompileError(err) => {
                let span = err.span();
                if let Some(src) = sources.get(fatal.source_id()) {
                    let (z_line, z_col) = src.pos_to_utf8_linecol(span.start.into_usize());
                    (z_line as u32 + 1, z_col as u32 + 1)
                } else {
                    (1, 1)
                }
            }
            _ => (1, 1),
        };
        let file = sources
            .get(fatal.source_id())
            .map(|s| s.name().to_string())
            .unwrap_or_else(|| script_name.to_string());
        out.push(WidgetCompileError {
            file,
            line,
            col,
            message: fatal.to_string(),
            snippet_lines: extract_snippet_lines(source_text, line),
        });
    }
    if out.is_empty() {
        out.push(fallback_compile_err(
            script_name,
            source_text,
            "compilation failed with unknown diagnostic".to_string(),
        ));
    }
    out
}

fn fallback_compile_err(file: &str, src: &str, message: String) -> WidgetCompileError {
    WidgetCompileError {
        file: file.to_string(),
        line: 1,
        col: 1,
        message,
        snippet_lines: extract_snippet_lines(src, 1),
    }
}

/// Extracts up to 3 surrounding 1-based source lines for Dev Inspector context display.
pub fn extract_snippet_lines(source_text: &str, target_line: u32) -> Vec<(u32, String)> {
    let start = target_line.saturating_sub(1).max(1);
    let end = target_line.saturating_add(1);
    source_text
        .lines()
        .enumerate()
        .filter_map(|(idx, text)| {
            let line_no = idx as u32 + 1;
            (line_no >= start && line_no <= end).then(|| (line_no, text.to_string()))
        })
        .collect()
}
