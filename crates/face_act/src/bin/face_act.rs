//! `face_act LINE.json TAKE.json ...`: performs lines and writes the takes.
//! `face_act --mouth LINE.json OUT.json` writes only how the mouth moves.
//! `face_act --script LINE.json OUT.json` writes the script that is made from
//! the moods of the line.

use face_act::{Line, direct::direct, lips, perform};

fn run(args: &[String]) -> Result<(), String> {
    let mouth = args.first().is_some_and(|arg| arg == "--mouth");
    let script = args.first().is_some_and(|arg| arg == "--script");
    for pair in args[usize::from(mouth || script)..].chunks(2) {
        let [from, to] = pair else {
            return Err("each line needs a file to write to".into());
        };
        let text = std::fs::read_to_string(from).map_err(|error| format!("{from}: {error}"))?;
        let line = Line::parse(&text).map_err(|error| format!("{from}: {error}"))?;
        let out = if mouth {
            let times: Vec<f32> = (0..=(line.length * 100.0) as usize)
                .map(|n| n as f32 / 100.0)
                .collect();
            let moved = lips::movement(&line, &times);
            serde_json::json!({ "rate": 100, "mouth": moved.mouth, "seal": moved.seal, "tuck": moved.tuck, "speaks": moved.speaks })
                .to_string()
        } else if script {
            serde_json::to_string(&direct(&line)).map_err(|error| error.to_string())?
        } else {
            serde_json::to_string(&perform(&line)).map_err(|error| error.to_string())?
        };
        std::fs::write(to, out).map_err(|error| format!("{to}: {error}"))?;
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = run(&args) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
