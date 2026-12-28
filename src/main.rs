use clap::Parser;
use rustmetrics::{errors::exit_code_of_error, run, Args, ExitError, RunStatus};

fn main() {
    let args = Args::parse();
    match run(args) {
        Ok(RunStatus::Ok) => {}
        Ok(RunStatus::ThresholdViolations) => std::process::exit(1),
        Err(err) => {
            eprintln!("error: {err:#}");
            if let Some(exit_err) = err.downcast_ref::<ExitError>() {
                if let Some(hint) = &exit_err.remediation {
                    eprintln!("remediation: {hint}");
                }
            }
            std::process::exit(exit_code_of_error(&err));
        }
    }
}
