//! On-demand UAC privilege elevation dispatcher and typed elevated command executor.

mod dispatch;
mod protocol;
#[cfg(test)]
mod tests;

pub use dispatch::{
    dispatch_elevated_op, execute_elevated_op, is_process_elevated, run_elevated_helper_files,
};
pub use protocol::{
    ELEVATED_CLI_FLAG, ElevatedExchangeFiles, cleanup_exchange_file, format_elevated_helper_args,
    read_request_file, read_result_file, validate_elevated_request, validate_helper_exe_path,
    write_request_file, write_result_file,
};
