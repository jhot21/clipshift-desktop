use std::process;

const SERVICE: &str = "clipshift";

/// Maps short key names to the full keyring entry names used by the app.
/// Must match the names used in `load_secret` in lib.rs.
const VALID_KEYS: &[(&str, &str)] = &[
    ("ntfy_token", "clipshift.ntfy_token"),
    ("passphrase", "clipshift.passphrase"),
];

fn resolve_key(short: &str) -> Option<&'static str> {
    VALID_KEYS
        .iter()
        .find(|(k, _)| *k == short)
        .map(|(_, full)| *full)
}

fn unknown_key_error(key: &str) -> ! {
    let valid: Vec<&str> = VALID_KEYS.iter().map(|(k, _)| *k).collect();
    eprintln!("Unknown key '{}'. Valid keys: {}", key, valid.join(", "));
    process::exit(1);
}

pub fn handle(args: &[String]) {
    let op = args[1].as_str();
    let key_short = match args.get(2) {
        Some(k) => k.as_str(),
        None => {
            eprintln!("Usage: {} <set|unset|get> <key> [value]", args[0]);
            process::exit(1);
        }
    };

    let full_key = match resolve_key(key_short) {
        Some(k) => k,
        None => unknown_key_error(key_short),
    };

    let entry = match keyring::Entry::new(SERVICE, full_key) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Keyring error: {e}");
            process::exit(1);
        }
    };

    match op {
        "set" => {
            let value = match args.get(3) {
                Some(v) => v.as_str(),
                None => {
                    eprintln!("Usage: set <key> <value>");
                    process::exit(1);
                }
            };
            if let Err(e) = entry.set_password(value) {
                eprintln!("Failed to set {key_short}: {e}");
                process::exit(1);
            }
            println!("Set {key_short} successfully.");
            println!("Restart ClipSHIFT for the change to take effect.");
        }
        "unset" => match entry.delete_credential() {
            Ok(()) => println!("Cleared {key_short}."),
            Err(keyring::Error::NoEntry) => {
                eprintln!("No secret stored for {key_short}.");
                process::exit(1);
            }
            Err(e) => {
                eprintln!("Failed to clear {key_short}: {e}");
                process::exit(1);
            }
        },
        "get" => match entry.get_password() {
            Ok(value) => println!("{value}"),
            Err(keyring::Error::NoEntry) => {
                eprintln!("No secret stored for {key_short}.");
                process::exit(1);
            }
            Err(e) => {
                eprintln!("Failed to get {key_short}: {e}");
                process::exit(1);
            }
        },
        _ => unreachable!("op already validated in main"),
    }
}
