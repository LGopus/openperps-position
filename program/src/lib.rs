//! OPP Position: bearer-instrument perp positions and streamed launch
//! liquidity on top of an OpenPerps deployment.
//!
//! This program deliberately owns NO market risk logic. The Percolator engine
//! (formally verified upstream) and the OpenPerps wrapper stay untouched;
//! OpenPerps Position is an OWNERSHIP layer over them:
//!
//! - The market authority of a position launch is a `[b"launch", market]` PDA
//!   of this program. No human holds the authority key, so the only powers
//!   that exist are the instructions written here.
//! - The House is funded exclusively by sweeping a launch escrow (the ATA of
//!   the launch PDA) that an EXTERNAL lock platform streams into. The creator
//!   never holds the tokens between the lock and the House.
//! - Every position is owned by a `[b"position", nft_mint]` PDA and its only
//!   key is a 1-of-1 SPL NFT, the position. Burn the position and the program
//!   flattens, settles, and pays out principal plus PnL to the holder, with no
//!   website, keeper, or creator in the loop.
#![cfg_attr(target_os = "solana", no_std)]

pub mod error;
pub mod instruction;
pub mod opcpi;
pub mod processor;
pub mod state;

// The pinocchio entrypoint installs an allocator and panic handler that only
// make sense (and only compile) on the SBF target; host builds and unit tests
// stay on std. Mirrors the upstream OpenPerps gating.
#[cfg(all(target_os = "solana", not(feature = "no-entrypoint")))]
mod entrypoint;

pub use processor::process_instruction;
