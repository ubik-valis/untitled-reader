//! The release's update signing (not part of the apps).
//!
//!   update_sign keygen <public-key-file>   Makes a new key pair: writes the public key (hex) to
//!                                          the file, prints the private key (hex) on stdout only,
//!                                          for piping straight into `gh secret set`.
//!   update_sign sign <file>                Signs the file with the private key from the
//!                                          UPDATE_SIGNING_KEY environment variable; writes
//!                                          <file>.sig (hex). Checks the result against the key
//!                                          built into the core, if there is one.

use ed25519_dalek::{Signer, SigningKey};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("keygen") if args.len() == 3 => {
            let mut seed = [0u8; 32];
            getrandom::fill(&mut seed).expect("no random numbers from the system");
            let sk = SigningKey::from_bytes(&seed);
            std::fs::write(&args[2], hex(sk.verifying_key().as_bytes()) + "\n").expect("can't write the public key");
            println!("{}", hex(&seed));
        }
        Some("sign") if args.len() == 3 => {
            let key = std::env::var("UPDATE_SIGNING_KEY").expect("UPDATE_SIGNING_KEY is not set");
            let bytes: Vec<u8> = (0..key.trim().len()).step_by(2).map(|i| u8::from_str_radix(&key.trim()[i..i + 2], 16).expect("the key isn't hex")).collect();
            let seed: [u8; 32] = bytes.try_into().expect("the key must be 32 bytes");
            let sk = SigningKey::from_bytes(&seed);
            let text = std::fs::read(&args[2]).expect("can't read the file");
            let sig = hex(&sk.sign(&text).to_bytes());
            if let Some(built_in) = reader_core::update::key() {
                assert_eq!(built_in, sk.verifying_key(), "this key doesn't match the public key built into the apps");
            }
            std::fs::write(format!("{}.sig", args[2]), sig + "\n").expect("can't write the signature");
        }
        _ => {
            eprintln!("usage: update_sign keygen <public-key-file> | update_sign sign <file>");
            std::process::exit(2);
        }
    }
}
