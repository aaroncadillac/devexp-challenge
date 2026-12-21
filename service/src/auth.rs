//! Constant-time bearer comparison. Both sides are hashed first so the
//! comparison has fixed length and does not leak the token length.
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Clone)]
pub struct Auth {
  expected: [u8; 32],
}

fn digest(s: &[u8]) -> [u8; 32] {
  Sha256::digest(s).into()
}

impl Auth {
  pub fn new(token: &str) -> Self {
    Self {
      expected: digest(format!("Bearer {token}").as_bytes()),
    }
  }

  pub fn check(&self, header: Option<&[u8]>) -> bool {
    let got = digest(header.unwrap_or(b""));
    let ok: bool = got.ct_eq(&self.expected).into();
    ok && header.is_some()
  }
}
