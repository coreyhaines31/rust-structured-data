use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(sdcheck::run(&args, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
}
