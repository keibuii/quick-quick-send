//! JavaScript bindings. Only SPAKE2 is exported: the key schedule runs in Web Crypto.

use wasm_bindgen::prelude::*;

use crate::pake::{Pake, Role};

/// One side of one SPAKE2 exchange (`new Pake("host" | "member", password)`).
#[wasm_bindgen(js_name = Pake)]
#[derive(Debug)]
pub struct JsPake(Pake);

#[wasm_bindgen(js_class = Pake)]
impl JsPake {
    #[wasm_bindgen(constructor)]
    pub fn new(role: &str, password: &[u8]) -> Result<JsPake, JsError> {
        let role = match role {
            "host" => Role::Host,
            "member" => Role::Member,
            _ => return Err(JsError::new("role must be \"host\" or \"member\"")),
        };
        Ok(Self(Pake::start(role, password)))
    }

    /// The 33-byte SPAKE2 message for the peer (without the mode byte).
    #[wasm_bindgen(getter)]
    pub fn message(&self) -> Vec<u8> {
        self.0.message().to_vec()
    }

    /// Returns `K_pake` (32 bytes). Single use.
    pub fn finish(&mut self, peer_message: &[u8]) -> Result<Vec<u8>, JsError> {
        self.0
            .finish(peer_message)
            .map(|k| k.to_vec())
            .map_err(|e| JsError::new(&e.to_string()))
    }
}
