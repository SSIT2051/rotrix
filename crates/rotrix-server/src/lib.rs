//! Rotrix control server library: the axum router and RPC dispatch, shared by
//! the `rotrixd` binary and the desktop launcher.

pub mod app;
pub mod handlers;
pub mod legacy_rpc;
pub mod nas_rpc;
pub mod nat_rpc;
pub mod platform_rpc;
pub mod plugins_rpc;
pub mod renderer_rpc;
pub mod torrents_rpc;
pub mod trackers_rpc;
