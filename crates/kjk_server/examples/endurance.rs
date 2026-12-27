//! The long check of a server (`kjk_server::probes::endurance`): `cargo run -p kjk_server
//! --features probes --example endurance -- <seconds> <players> <seed>`. It lasts 60 seconds with
//! 12 players when the numbers are left out. When it fails, its folder stays, with what each
//! process said.

use std::process::ExitCode;
use std::time::Duration;

use kjk_server::probes::endurance::{Plan, endures, serve};

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    // The check starts this program again for each process of the server.
    if let Some(done) = serve(&words) {
        return match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                println!("{why}");
                ExitCode::FAILURE
            }
        };
    }
    let number = |nth: usize, usual: u64| {
        let word = words.get(nth).and_then(|word| word.parse().ok());
        word.unwrap_or(usual)
    };
    let plan = Plan {
        folder: std::env::temp_dir().join(format!("kjk-endurance-{}", std::process::id())),
        lasts: Duration::from_secs(number(0, 60)),
        players: u8::try_from(number(1, 12)).unwrap_or(u8::MAX),
        seed: number(2, 1),
    };
    match endures(&plan, &|what| println!("{what}")) {
        Ok(what) => {
            let _ = std::fs::remove_dir_all(&plan.folder);
            println!("The check is complete: {what}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!(
                "The check failed: {why}\nEverything is in {}",
                plan.folder.display()
            );
            ExitCode::FAILURE
        }
    }
}
