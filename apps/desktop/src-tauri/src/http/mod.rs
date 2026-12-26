//! The app's outbound HTTP: the proxy every request of the frontend goes
//! through, its cache, and the regional nodes it picks from.

mod cache;
mod endpoints;
pub mod proxy;
