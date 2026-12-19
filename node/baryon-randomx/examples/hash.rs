//! The RandomX hash of one input under one key, both given in hexadecimal.
//! Added by the Baryon project, 2026.
//!
//! ```text
//! cargo run -p baryon-randomx --example hash -- <key in hex> <input in hex>
//! ```
//!
//! Hashes with the flags that the engine chooses for this machine and with
//! the interpreter, and stops unless the two agree. The outputs that the
//! tests of the consensus crate pin were computed with it.

use std::process::ExitCode;
use std::sync::Arc;

use baryon_randomx::hex;
use baryon_randomx::Cache;
use baryon_randomx::Engine;
use baryon_randomx::Vm;

fn bytes(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [key, input] = arguments.as_slice() else {
        eprintln!("usage: hash <key in hex> <input in hex>");
        return ExitCode::FAILURE;
    };
    let (Some(key), Some(input)) = (bytes(key), bytes(input)) else {
        eprintln!("key and input must be hexadecimal, two digits a byte");
        return ExitCode::FAILURE;
    };

    let engine = match Engine::start() {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("RandomX did not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("hashing with {} and with the interpreter", engine.flags());
    if let Some(error) = engine.jit_refused() {
        eprintln!("the JIT compiler was refused: {error}");
    }
    let outputs = Cache::new(engine.flags(), &key)
        .map(Arc::new)
        .and_then(|cache| {
            let chosen = Vm::new(&cache)?.hash(&input)?;
            let interpreted = Vm::with_flags(&cache, engine.flags().without_jit())?.hash(&input)?;
            Ok((chosen, interpreted))
        });
    match outputs {
        Ok((chosen, interpreted)) if chosen == interpreted => {
            println!("{}", hex(&chosen));
            ExitCode::SUCCESS
        }
        Ok((chosen, interpreted)) => {
            eprintln!(
                "{} gives {} and the interpreter {}",
                engine.flags(),
                hex(&chosen),
                hex(&interpreted)
            );
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
