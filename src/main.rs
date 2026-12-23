use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "Remove embedded audio and video from a .pptx, using the first video frame when a poster is missing.

Usage: pptx-squash <INPUT.pptx> [OUTPUT.pptx]

The default output is INPUT.squashed.pptx. Existing files are never overwritten.
Removed media cannot be recovered from the output. Keep the original.";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        [arg] if arg == "--version" || arg == "-V" => {
            println!("pptx-squash {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            let args = args.strip_prefix(&[OsString::from("--")]).unwrap_or(&args);
            let (input, output) = match args {
                [input] if !input.is_empty() => {
                    let input = Path::new(input);
                    (input, default_output(input))
                }
                [input, output] if !input.is_empty() && !output.is_empty() => {
                    (Path::new(input), PathBuf::from(output))
                }
                _ => {
                    eprintln!("{HELP}");
                    return ExitCode::from(2);
                }
            };
            match pptx_squash::squash(input, &output) {
                Ok(report) => {
                    println!(
                        "{}\n{} media part(s) removed, {} → {} bytes",
                        output.display(),
                        report.removed_parts,
                        report.input_bytes,
                        report.output_bytes,
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!(
                        "pptx-squash: {} → {}: {error}",
                        input.display(),
                        output.display()
                    );
                    ExitCode::FAILURE
                }
            }
        }
    }
}

fn default_output(input: &Path) -> PathBuf {
    let mut name = input.file_stem().unwrap_or(input.as_os_str()).to_owned();
    name.push(".squashed.pptx");
    input.with_file_name(name)
}
