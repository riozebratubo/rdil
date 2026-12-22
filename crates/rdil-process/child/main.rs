//! What rdil-process's tests start (DIL's process/test/process_child.cpp): one mode per
//! run, named by the first argument.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
    let num = |i: usize| arg(i).parse::<u64>().unwrap_or(0);
    let code = match arg(1).as_str() {
        "echo" => {
            let mut buf = [0u8; 4096];
            let (mut i, mut o) = (std::io::stdin(), std::io::stdout());
            while let Ok(n) = i.read(&mut buf) {
                if n == 0 || o.write_all(&buf[..n]).and_then(|()| o.flush()).is_err() {
                    break;
                }
            }
            0
        }
        "lines" => {
            let mut o = std::io::stdout().lock();
            for i in 0..num(2) {
                let _ = writeln!(o, "line {i}");
            }
            0
        }
        "both" => {
            for _ in 0..3 {
                print!("out\n");
                let _ = std::io::stdout().flush();
                eprint!("err\n");
                let _ = std::io::stderr().flush();
            }
            0
        }
        "exit" => arg(2).parse().unwrap_or(0),
        "sleep" => {
            std::thread::sleep(Duration::from_millis(num(2)));
            3
        }
        "env" => {
            print!("{}", std::env::var(arg(2)).unwrap_or_else(|_| "<unset>".into()));
            0
        }
        "cwd" => {
            print!("{}", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_else(|_| "?".into()));
            0
        }
        "args" => {
            for x in &a[2..] {
                println!("[{x}]");
            }
            0
        }
        "chatter" => {
            let chunk = vec![b'c'; 65536];
            let until = Instant::now() + Duration::from_millis(num(2));
            let mut o = std::io::stdout();
            let mut code = 4;
            while Instant::now() < until {
                if o.write_all(&chunk).and_then(|()| o.flush()).is_err() {
                    // the reader has gone
                    code = 5;
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            code
        }
        m @ ("orphan" | "orphan-chatter") => {
            let grand = if m == "orphan" { "sleep" } else { "chatter" };
            // the grandchild inherits this one's standard handles, and outlives it
            let _ = std::process::Command::new(&a[0]).args([grand, &arg(2)]).spawn();
            println!("parent done");
            let _ = std::io::stdout().flush();
            0
        }
        _ => 101,
    };
    std::process::exit(code);
}
