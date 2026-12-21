//! Portable protocol types only. No socket listener or privileged RPC transport.
pub mod pb {
    tonic::include_proto!("lmm.core.v1");
}
