//! Port of Motrix `src/shared/utils/rpc-secret.ts`.
//!
//! Eight characters from the same 55-symbol alphabet (no `I`, `l`, `O`, `0`,
//! `1`), so a secret stays readable aloud and opaque to casual probes.

pub const RPC_SECRET_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
pub const DEFAULT_RPC_SECRET_LENGTH: usize = 8;

/// Uniform draw from the alphabet. Modulo bias is avoided by rejecting bytes
/// that fall outside the largest multiple of the alphabet length.
pub fn generate_rpc_secret(length: usize) -> String {
    let mut out = String::with_capacity(length);
    let modulus = RPC_SECRET_ALPHABET.len();
    let limit = 256 - (256 % modulus);
    let mut buffer = [0u8; 64];
    while out.len() < length {
        getrandom::getrandom(&mut buffer).expect("operating system entropy");
        for byte in buffer {
            if (byte as usize) < limit && out.len() < length {
                out.push(RPC_SECRET_ALPHABET[byte as usize % modulus] as char);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn secret_uses_the_motrix_alphabet_and_length() {
        let secret = generate_rpc_secret(DEFAULT_RPC_SECRET_LENGTH);
        assert_eq!(secret.chars().count(), DEFAULT_RPC_SECRET_LENGTH);
        assert!(secret.bytes().all(|b| RPC_SECRET_ALPHABET.contains(&b)));
        for forbidden in ['I', 'l', 'O', '0', '1'] {
            assert!(!secret.contains(forbidden));
        }
    }

    #[test]
    fn secrets_do_not_repeat_across_draws() {
        let draws: HashSet<String> = (0..200).map(|_| generate_rpc_secret(8)).collect();
        assert!(
            draws.len() > 190,
            "suspicious collision rate: {}",
            draws.len()
        );
    }

    #[test]
    fn every_alphabet_symbol_is_reachable() {
        let mut seen: HashSet<char> = HashSet::new();
        for _ in 0..200 {
            seen.extend(generate_rpc_secret(16).chars());
        }
        assert_eq!(seen.len(), RPC_SECRET_ALPHABET.len());
    }
}
