use std::process::{ExitCode, Termination};

fn outcome(ok: bool) -> Result<ExitCode, &'static str> {
    if ok {
        Ok(ExitCode::from(117))
    } else {
        Ok(ExitCode::FAILURE)
    }
}

fn main() -> impl Termination {
    outcome(true)
}
