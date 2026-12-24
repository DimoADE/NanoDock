//! On-demand UAC privilege elevation dispatcher and typed elevated command executor.

mod dispatch;
mod protocol;
#[cfg(test)]
mod tests;
mod worker_pipe;

pub use dispatch::{
    dispatch_elevated_op, execute_elevated_op, is_process_elevated, run_elevated_helper_files,
};
pub use protocol::{
    ELEVATED_CLI_FLAG, ElevatedExchangeFiles, cleanup_exchange_file, format_elevated_helper_args,
    read_request_file, read_result_file, validate_elevated_request, validate_helper_exe_path,
    write_request_file, write_result_file,
};
pub use worker_pipe::{
    ELEVATED_PARENT_PID_ENV, ELEVATED_PIPE_FLAG, ELEVATED_TOKEN_ENV, ELEVATED_WORKER_FLAG,
    ElevatedWorkerPipeServer, MAX_WORKER_PIPE_MESSAGE_BYTES, WorkerPipeEnvelope, constant_time_eq,
    decode_pipe_frame, dispatch_elevated_worker_cli, elevated_pipe_name, encode_pipe_frame,
    format_elevated_worker_args, generate_worker_pipe_id, generate_worker_session_token,
    parse_elevated_worker_args, run_elevated_worker_pipe, run_elevated_worker_pipe_with_context,
    validate_pipe_id, validate_session_token, verify_parent_process,
};
