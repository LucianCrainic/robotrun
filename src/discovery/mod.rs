//! Side-effect-free plain-text source discovery with metadata caching.
mod parser;
mod scanner;
pub use scanner::{DiscoveryCache, directory_signature, discover};
