use pptx_squash::Options;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "Remove embedded audio/video and fonts, and compress pictures in a .pptx.

Usage: pptx-squash [--keep-images] [--keep-fonts] <INPUT.pptx> [OUTPUT.pptx]

  --keep-images  Preserve original pictures instead of resizing and recompressing
  --keep-fonts   Keep embedded fonts to avoid font substitution on other computers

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
            let mut args = args.as_slice();
            let mut options = Options::default();
            while let Some((arg, rest)) = args.split_first() {
                if arg == "--keep-images" {
                    options.compress_images = false;
                } else if arg == "--keep-fonts" {
                    options.remove_fonts = false;
                } else if arg == "--" {
                    args = rest;
                    break;
                } else if arg.as_encoded_bytes().starts_with(b"-") {
                    eprintln!("{HELP}");
                    return ExitCode::from(2);
                } else {
                    break;
                }
                args = rest;
            }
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
            match pptx_squash::squash_with_options(input, &output, options) {
                Ok(report) => {
                    println!(
                        "{}\n{} media part(s) removed, {} image(s) compressed, {} font file(s) removed, {} → {} bytes",
                        output.display(),
                        report.removed_parts,
                        report.compressed_images,
                        report.removed_fonts,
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
