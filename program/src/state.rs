//! Account state. One account type: `Launch`, the per-market record that binds
//! a position launch to one OpenPerps deployment, one market, one mint, one
//! escrow, and one (optional, fixed-at-birth) reclaim policy.
//!
//! Positions have NO state account on purpose: a position is fully described
//! by its position NFT mint. The owner of the OpenPerps portfolio is the
//! `[POSITION_SEED, nft_mint]` PDA, so `(nft_mint, market)` re-derives
//! everything and there is nothing extra to create, rent, or forget.

use crate::error::PositionError;

/// PDA seed for the per-market launch state AND the market authority:
/// `[LAUNCH_SEED, market]`.
pub const LAUNCH_SEED: &[u8] = b"launch";
/// PDA seed for a position owner: `[POSITION_SEED, nft_mint]`.
pub const POSITION_SEED: &[u8] = b"position";

pub const LAUNCH_DISCRIMINATOR: [u8; 8] = *b"OPLAUNCH";
pub const LAUNCH_VERSION: u8 = 1;

/// Fixed layout size of a `Launch` account.
pub const LAUNCH_SIZE: usize = 200;

// Byte offsets of the Launch layout. Kept explicit (no packed structs, no
// bytemuck) so the layout is auditable at a glance and stable by construction.
const OFF_DISC: usize = 0; //  8 bytes
const OFF_VERSION: usize = 8; //  1 byte
const OFF_LAUNCH_BUMP: usize = 9; //  1 byte
// 10..16 reserved (zeroed)
const OFF_OPENPERPS: usize = 16; // 32 bytes
const OFF_MARKET: usize = 48; // 32 bytes
const OFF_MINT: usize = 80; // 32 bytes
const OFF_ESCROW: usize = 112; // 32 bytes
const OFF_CREATOR: usize = 144; // 32 bytes
const OFF_RECLAIM_SLOT: usize = 176; //  8 bytes
const OFF_CREATED_SLOT: usize = 184; //  8 bytes
const OFF_SWEPT_TOTAL: usize = 192; //  8 bytes

/// Decoded view of a `Launch` account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launch {
    pub launch_bump: u8,
    pub openperps_program: [u8; 32],
    pub market: [u8; 32],
    pub mint: [u8; 32],
    pub escrow: [u8; 32],
    pub creator: [u8; 32],
    /// Slot after which `ReclaimHouse` is allowed. 0 = the seed is committed
    /// forever (never reclaimable). Fixed at `InitLaunch`, never mutable.
    pub reclaim_slot: u64,
    pub created_slot: u64,
    /// Lifetime total moved escrow -> House by `SweepToHouse`, in token atoms.
    pub swept_total: u64,
}

fn read_32(buf: &[u8], off: usize) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&buf[off..off + 32]);
    out
}

fn read_u64(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

/// Decode a `Launch` account, verifying size + discriminator + version.
pub fn launch_of(buf: &[u8]) -> Result<Launch, PositionError> {
    if buf.len() < LAUNCH_SIZE {
        return Err(PositionError::InvalidAccountData);
    }
    if buf[OFF_DISC..OFF_DISC + 8] != LAUNCH_DISCRIMINATOR {
        return Err(PositionError::InvalidAccountData);
    }
    if buf[OFF_VERSION] != LAUNCH_VERSION {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(Launch {
        launch_bump: buf[OFF_LAUNCH_BUMP],
        openperps_program: read_32(buf, OFF_OPENPERPS),
        market: read_32(buf, OFF_MARKET),
        mint: read_32(buf, OFF_MINT),
        escrow: read_32(buf, OFF_ESCROW),
        creator: read_32(buf, OFF_CREATOR),
        reclaim_slot: read_u64(buf, OFF_RECLAIM_SLOT),
        created_slot: read_u64(buf, OFF_CREATED_SLOT),
        swept_total: read_u64(buf, OFF_SWEPT_TOTAL),
    })
}

/// Initialize a freshly created (zeroed) `Launch` account buffer.
#[allow(clippy::too_many_arguments)]
pub fn init_launch_buffer(
    buf: &mut [u8],
    launch_bump: u8,
    openperps_program: &[u8; 32],
    market: &[u8; 32],
    mint: &[u8; 32],
    escrow: &[u8; 32],
    creator: &[u8; 32],
    reclaim_slot: u64,
    created_slot: u64,
) -> Result<(), PositionError> {
    if buf.len() < LAUNCH_SIZE {
        return Err(PositionError::InvalidAccountData);
    }
    if buf[OFF_DISC..OFF_DISC + 8] == LAUNCH_DISCRIMINATOR {
        return Err(PositionError::AccountAlreadyInitialized);
    }
    buf[OFF_DISC..OFF_DISC + 8].copy_from_slice(&LAUNCH_DISCRIMINATOR);
    buf[OFF_VERSION] = LAUNCH_VERSION;
    buf[OFF_LAUNCH_BUMP] = launch_bump;
    buf[10..16].fill(0);
    buf[OFF_OPENPERPS..OFF_OPENPERPS + 32].copy_from_slice(openperps_program);
    buf[OFF_MARKET..OFF_MARKET + 32].copy_from_slice(market);
    buf[OFF_MINT..OFF_MINT + 32].copy_from_slice(mint);
    buf[OFF_ESCROW..OFF_ESCROW + 32].copy_from_slice(escrow);
    buf[OFF_CREATOR..OFF_CREATOR + 32].copy_from_slice(creator);
    buf[OFF_RECLAIM_SLOT..OFF_RECLAIM_SLOT + 8].copy_from_slice(&reclaim_slot.to_le_bytes());
    buf[OFF_CREATED_SLOT..OFF_CREATED_SLOT + 8].copy_from_slice(&created_slot.to_le_bytes());
    buf[OFF_SWEPT_TOTAL..OFF_SWEPT_TOTAL + 8].copy_from_slice(&0u64.to_le_bytes());
    Ok(())
}

/// Add a swept amount to the lifetime counter (saturating: the counter is
/// informational, it must never be able to block a sweep).
pub fn add_swept_total(buf: &mut [u8], amount: u64) -> Result<(), PositionError> {
    if buf.len() < LAUNCH_SIZE {
        return Err(PositionError::InvalidAccountData);
    }
    let cur = read_u64(buf, OFF_SWEPT_TOTAL);
    let next = cur.saturating_add(amount);
    buf[OFF_SWEPT_TOTAL..OFF_SWEPT_TOTAL + 8].copy_from_slice(&next.to_le_bytes());
    Ok(())
}

// ---------- SPL token account / mint raw reads ----------
// Minimal, offset-exact reads of SPL Token v1 layouts. Callers verify the
// account is owned by the SPL Token program before trusting any field.

/// SPL TokenAccount: mint pubkey at offset 0.
pub fn token_account_mint(data: &[u8]) -> Result<[u8; 32], PositionError> {
    if data.len() < 72 {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(read_32(data, 0))
}

/// SPL TokenAccount: owner pubkey at offset 32.
pub fn token_account_owner(data: &[u8]) -> Result<[u8; 32], PositionError> {
    if data.len() < 72 {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(read_32(data, 32))
}

/// SPL TokenAccount: amount (u64 LE) at offset 64.
pub fn token_account_amount(data: &[u8]) -> Result<u64, PositionError> {
    if data.len() < 72 {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(read_u64(data, 64))
}

/// Verify an SPL Mint is a well-formed, un-minted position NFT mint:
/// initialized, 0 decimals, 0 supply, mint authority == `expected_authority`,
/// and NO freeze authority (a freezable position could be griefed).
pub fn verify_position_mint(data: &[u8], expected_authority: &[u8; 32]) -> Result<(), PositionError> {
    if data.len() < 82 {
        return Err(PositionError::InvalidPositionMint);
    }
    let authority_tag = u32::from_le_bytes(data[0..4].try_into().unwrap());
    let supply = read_u64(data, 36);
    let decimals = data[44];
    let initialized = data[45];
    let freeze_tag = u32::from_le_bytes(data[46..50].try_into().unwrap());
    if initialized != 1
        || decimals != 0
        || supply != 0
        || authority_tag != 1
        || &read_32(data, 4) != expected_authority
        || freeze_tag != 0
    {
        return Err(PositionError::InvalidPositionMint);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_roundtrip() {
        let mut buf = vec![0u8; LAUNCH_SIZE];
        init_launch_buffer(
            &mut buf,
            254,
            &[1u8; 32],
            &[2u8; 32],
            &[3u8; 32],
            &[4u8; 32],
            &[5u8; 32],
            123_456,
            42,
        )
        .unwrap();
        let l = launch_of(&buf).unwrap();
        assert_eq!(l.launch_bump, 254);
        assert_eq!(l.openperps_program, [1u8; 32]);
        assert_eq!(l.market, [2u8; 32]);
        assert_eq!(l.mint, [3u8; 32]);
        assert_eq!(l.escrow, [4u8; 32]);
        assert_eq!(l.creator, [5u8; 32]);
        assert_eq!(l.reclaim_slot, 123_456);
        assert_eq!(l.created_slot, 42);
        assert_eq!(l.swept_total, 0);

        add_swept_total(&mut buf, 1_000).unwrap();
        add_swept_total(&mut buf, u64::MAX).unwrap();
        assert_eq!(launch_of(&buf).unwrap().swept_total, u64::MAX);
    }

    #[test]
    fn double_init_rejected() {
        let mut buf = vec![0u8; LAUNCH_SIZE];
        init_launch_buffer(&mut buf, 1, &[0; 32], &[0; 32], &[0; 32], &[0; 32], &[0; 32], 0, 0)
            .unwrap();
        assert_eq!(
            init_launch_buffer(&mut buf, 1, &[0; 32], &[0; 32], &[0; 32], &[0; 32], &[0; 32], 0, 0),
            Err(PositionError::AccountAlreadyInitialized)
        );
    }

    #[test]
    fn position_mint_checks() {
        let auth = [7u8; 32];
        let mut mint = vec![0u8; 82];
        mint[0..4].copy_from_slice(&1u32.to_le_bytes()); // authority = Some
        mint[4..36].copy_from_slice(&auth);
        mint[45] = 1; // initialized
        assert!(verify_position_mint(&mint, &auth).is_ok());

        // Non-zero supply refused.
        let mut bad = mint.clone();
        bad[36] = 1;
        assert!(verify_position_mint(&bad, &auth).is_err());
        // Wrong authority refused.
        assert!(verify_position_mint(&mint, &[8u8; 32]).is_err());
        // Freeze authority refused.
        let mut frozen = mint.clone();
        frozen[46..50].copy_from_slice(&1u32.to_le_bytes());
        assert!(verify_position_mint(&frozen, &auth).is_err());
        // Non-zero decimals refused.
        let mut dec = mint.clone();
        dec[44] = 6;
        assert!(verify_position_mint(&dec, &auth).is_err());
    }

    #[test]
    fn token_account_reads() {
        let mut acc = vec![0u8; 165];
        acc[0..32].copy_from_slice(&[9u8; 32]);
        acc[32..64].copy_from_slice(&[10u8; 32]);
        acc[64..72].copy_from_slice(&777u64.to_le_bytes());
        assert_eq!(token_account_mint(&acc).unwrap(), [9u8; 32]);
        assert_eq!(token_account_owner(&acc).unwrap(), [10u8; 32]);
        assert_eq!(token_account_amount(&acc).unwrap(), 777);
    }
}
