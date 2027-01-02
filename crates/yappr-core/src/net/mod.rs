//! Using another computer's model, and letting others use this one.
//!
//! One WebSocket over TLS per pair of computers. The server proves who it is
//! with a certificate whose fingerprint was in the pairing code, the client
//! with a token it got while pairing.
//!
//! The client, the messages and the codes are in `yappr_link`, because the
//! phone app needs them too.

pub mod identity;
pub mod reach;
pub mod server;

#[cfg(test)]
mod tests;

pub use yappr_link::{client, code, protocol, runtime, tls};
