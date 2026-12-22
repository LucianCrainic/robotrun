//! Side-effect-free plain-text source discovery with metadata caching.
mod native;
mod parser;
mod scanner;
pub use scanner::{DiscoveryCache, directory_signature, discover};
