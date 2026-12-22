//! Утилита издателя для выпуска приложений с подписью.
use std::process::ExitCode;
use tn_update::signing::{self, Package};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tn-release — {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [cmd, file] if cmd == "keygen" => {
            println!("{}", signing::generate(file.as_ref())?);
        }
        [cmd, file] if cmd == "public-key" => {
            println!("{}", signing::public_key(file.as_ref())?);
        }
        [
            cmd,
            key,
            repository,
            app_id,
            tag,
            binary,
            target,
            input,
            out,
        ] if cmd == "sign" => {
            let package = Package {
                repository,
                app_id,
                tag,
                binary,
                target,
            };
            let (file, sig) = package.sign(key.as_ref(), input.as_ref(), out.as_ref())?;
            println!("{}\n{}", file.display(), sig.display());
        }
        _ => {
            return Err("tn-release keygen KEY_FILE\ntn-release public-key KEY_FILE\ntn-release sign KEY_FILE OWNER/REPO APP_ID TAG BINARY TARGET INPUT OUT_DIR".into());
        }
    }
    Ok(())
}
