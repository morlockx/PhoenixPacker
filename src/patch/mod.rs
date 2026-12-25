// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

mod access;
mod experiments;
mod pe;

use std::fmt;

pub use access::patch_access;
pub use experiments::patch_experiments;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    Invalid(&'static str),
    Unsupported(&'static str),
    NoFunction,
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Invalid(reason) | Self::Unsupported(reason) => f.write_str(reason),
            Self::NoFunction => f.write_str("Reference without a function boundary."),
        }
    }
}

impl std::error::Error for PatchError {}
