#![forbid(unsafe_code)]

use ferry_platform::{BinaryKind, Platform};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("ferry {}", env!("CARGO_PKG_VERSION")),
        Some("doctor") => doctor(),
        _ => {
            eprintln!("usage: ferry <--version | doctor>");
            std::process::exit(2);
        }
    }
}

/// Shows what Ferry detects on this machine.
fn doctor() {
    let p = ferry_platform::Current;
    println!("data dir: {}", p.data_dir().display());
    for kind in [
        BinaryKind::Ssh,
        BinaryKind::SessionManagerPlugin,
        BinaryKind::AwsCli,
    ] {
        match p.find_binary(kind) {
            Some(path) => println!("{kind:?}: {}", path.display()),
            None => println!("{kind:?}: not found"),
        }
    }
    println!("terminals: {:?}", p.installed_terminals());
}
