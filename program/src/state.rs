//! Account state. One account type: `Launch`, the per-market record that binds
//! a position launch to one OpenPerps deployment, one market, one mint, one
//! escrow, and one (optional, fixed-at-birth) reclaim policy.
//!
//! Positions have NO state account on purpose: a position is fully described
//! by its position NFT mint. The owner of the OpenPerps portfolio is the
//! `[POSITION_SEED, nft_mint]` PDA, so `(nft_mint, market)` re-derives
//! everything and there is nothing extra to create, rent, or forget.

use crate::error::PositionError;

/// PDA seed for the per-market launch AUTHORITY: `[LAUNCH_SEED, market]`.
/// This PDA is the OpenPerps market authority and the escrow owner. It is
/// deliberately DATA-FREE (system-owned, lamports only): the upstream
/// program pays rent out of the authority via System transfers, and the
/// System program refuses a transfer whose source carries data.
pub const LAUNCH_SEED: &[u8] = b"launch";
/// PDA seed for the per-market launch STATE account: `[STATE_SEED, market]`.
pub const STATE_SEED: &[u8] = b"state";
/// PDA seed for a position owner: `[POSITION_SEED, nft_mint]`.
pub const POSITION_SEED: &[u8] = b"position";
/// OpenPerps portfolio seed (`[PORTFOLIO_SEED, owner, market]` under the
/// OpenPerps program). Local copy, pinned to upstream by a host unit test.
pub const PORTFOLIO_SEED: &[u8] = b"portfolio";

pub const LAUNCH_DISCRIMINATOR: [u8; 8] = *b"OPLAUNCH";
pub const LAUNCH_VERSION: u8 = 1;

/// Fixed layout size of a `Launch` account.
pub const LAUNCH_SIZE: usize = 200;

// Byte offsets of the Launch layout. Kept explicit (no packed structs, no
// bytemuck) so the layout is auditable at a glance and stable by construction.
const OFF_DISC: usize = 0; //  8 bytes
const OFF_VERSION: usize = 8; //  1 byte
const OFF_STATE_BUMP: usize = 9; //  1 byte
const OFF_AUTHORITY_BUMP: usize = 10; //  1 byte
// 11..16 reserved (zeroed)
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
    pub state_bump: u8,
    pub authority_bump: u8,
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
        state_bump: buf[OFF_STATE_BUMP],
        authority_bump: buf[OFF_AUTHORITY_BUMP],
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
    state_bump: u8,
    authority_bump: u8,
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
    buf[OFF_STATE_BUMP] = state_bump;
    buf[OFF_AUTHORITY_BUMP] = authority_bump;
    buf[11..16].fill(0);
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

// Token-2022 extension type ids (TLV `type` field).
const EXT_MINT_CLOSE_AUTHORITY: u16 = 3;
const EXT_METADATA_POINTER: u16 = 18;
/// Offset of the account-type byte in an extended Token-2022 account, and the
/// start of its TLV region.
const T22_ACCOUNT_TYPE_OFFSET: usize = 165;
const T22_TLV_OFFSET: usize = 166;
const T22_ACCOUNT_TYPE_MINT: u8 = 1;

/// Verify a Token-2022 mint is a well-formed, un-minted position NFT mint:
///
/// - base fields: initialized, 0 decimals, 0 supply, mint authority ==
///   `expected_authority` (the position PDA), NO freeze authority (a
///   freezable position NFT could be griefed into un-redeemability);
/// - extension TLV: EXACTLY the whitelisted set. `MintCloseAuthority` must be
///   present and equal the position PDA (otherwise the burn-to-close rent
///   reclaim would fail forever), `MetadataPointer` must be present and point
///   at the mint itself (self-contained on-chain metadata). Any other
///   extension is refused outright: a `PermanentDelegate` could seize the
///   NFT, a `TransferHook` could veto transfers, `DefaultAccountState` could
///   freeze holders. A whitelist cannot be surprised by new extensions.
pub fn verify_position_mint(
    data: &[u8],
    mint_key: &[u8; 32],
    expected_authority: &[u8; 32],
) -> Result<(), PositionError> {
    if data.len() < T22_TLV_OFFSET {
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
        || data[T22_ACCOUNT_TYPE_OFFSET] != T22_ACCOUNT_TYPE_MINT
    {
        return Err(PositionError::InvalidPositionMint);
    }

    // Walk the TLV entries: (type u16 LE, length u16 LE, data).
    let mut off = T22_TLV_OFFSET;
    let mut close_authority_ok = false;
    let mut metadata_pointer_ok = false;
    while off + 4 <= data.len() {
        let ext_type = u16::from_le_bytes(data[off..off + 2].try_into().unwrap());
        let ext_len = u16::from_le_bytes(data[off + 2..off + 4].try_into().unwrap()) as usize;
        if ext_type == 0 {
            break; // padding / uninitialized tail
        }
        let body = off + 4;
        if body + ext_len > data.len() {
            return Err(PositionError::InvalidPositionMint);
        }
        match ext_type {
            EXT_MINT_CLOSE_AUTHORITY => {
                // OptionalNonZeroPubkey: 32 bytes, zero = none.
                if ext_len != 32 || &read_32(data, body) != expected_authority {
                    return Err(PositionError::InvalidPositionMint);
                }
                close_authority_ok = true;
            }
            EXT_METADATA_POINTER => {
                // authority (32) + metadata_address (32); the pointer must aim at the mint
                // itself so wallets read the embedded metadata, AND its update authority must
                // be the position PDA (or None) — else the mint creator keeps the right to
                // re-aim the pointer at spoofed metadata after the position opens (R20-1).
                if ext_len != 64 {
                    return Err(PositionError::InvalidPositionMint);
                }
                let pointer_authority = read_32(data, body);
                if &read_32(data, body + 32) != mint_key
                    || (&pointer_authority != expected_authority && pointer_authority != [0u8; 32])
                {
                    return Err(PositionError::InvalidPositionMint);
                }
                metadata_pointer_ok = true;
            }
            _ => return Err(PositionError::InvalidPositionMint),
        }
        off = body + ext_len;
    }
    if !close_authority_ok || !metadata_pointer_ok {
        return Err(PositionError::InvalidPositionMint);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portfolio_seed_pinned_to_upstream() {
        assert_eq!(PORTFOLIO_SEED, openperps_program::state::PORTFOLIO_SEED);
    }

    #[test]
    fn launch_roundtrip() {
        let mut buf = vec![0u8; LAUNCH_SIZE];
        init_launch_buffer(
            &mut buf,
            253,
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
        assert_eq!(l.state_bump, 253);
        assert_eq!(l.authority_bump, 254);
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
        init_launch_buffer(&mut buf, 1, 1, &[0; 32], &[0; 32], &[0; 32], &[0; 32], &[0; 32], 0, 0)
            .unwrap();
        assert_eq!(
            init_launch_buffer(&mut buf, 1, 1, &[0; 32], &[0; 32], &[0; 32], &[0; 32], &[0; 32], 0, 0),
            Err(PositionError::AccountAlreadyInitialized)
        );
    }

    /// Build a well-formed Token-2022 position mint buffer: base mint fields,
    /// account-type byte, then MintCloseAuthority + MetadataPointer TLV.
    fn t22_mint(auth: &[u8; 32], mint_key: &[u8; 32]) -> Vec<u8> {
        let mut m = vec![0u8; 270];
        m[0..4].copy_from_slice(&1u32.to_le_bytes()); // mint authority = Some
        m[4..36].copy_from_slice(auth);
        m[45] = 1; // initialized
        m[165] = 1; // AccountType::Mint
        let mut o = 166;
        // MintCloseAuthority(3): 32 bytes.
        m[o..o + 2].copy_from_slice(&3u16.to_le_bytes());
        m[o + 2..o + 4].copy_from_slice(&32u16.to_le_bytes());
        m[o + 4..o + 36].copy_from_slice(auth);
        o += 36;
        // MetadataPointer(18): authority(32) + metadata_address(32) == mint.
        m[o..o + 2].copy_from_slice(&18u16.to_le_bytes());
        m[o + 2..o + 4].copy_from_slice(&64u16.to_le_bytes());
        m[o + 36..o + 68].copy_from_slice(mint_key);
        m
    }

    #[test]
    fn position_mint_checks() {
        let auth = [7u8; 32];
        let mint_key = [9u8; 32];
        let mint = t22_mint(&auth, &mint_key);
        assert!(verify_position_mint(&mint, &mint_key, &auth).is_ok());

        // Non-zero supply refused.
        let mut bad = mint.clone();
        bad[36] = 1;
        assert!(verify_position_mint(&bad, &mint_key, &auth).is_err());
        // Wrong mint authority refused.
        assert!(verify_position_mint(&mint, &mint_key, &[8u8; 32]).is_err());
        // Freeze authority refused.
        let mut frozen = mint.clone();
        frozen[46..50].copy_from_slice(&1u32.to_le_bytes());
        assert!(verify_position_mint(&frozen, &mint_key, &auth).is_err());
        // Non-zero decimals refused.
        let mut dec = mint.clone();
        dec[44] = 6;
        assert!(verify_position_mint(&dec, &mint_key, &auth).is_err());
        // Plain 82-byte v1 mint refused (no extensions at all).
        let mut v1 = vec![0u8; 82];
        v1[0..4].copy_from_slice(&1u32.to_le_bytes());
        v1[4..36].copy_from_slice(&auth);
        v1[45] = 1;
        assert!(verify_position_mint(&v1, &mint_key, &auth).is_err());
        // Wrong close authority refused.
        let mut wrong_close = mint.clone();
        wrong_close[170..202].copy_from_slice(&[8u8; 32]);
        assert!(verify_position_mint(&wrong_close, &mint_key, &auth).is_err());
        // Metadata pointer aimed elsewhere refused.
        let mut wrong_ptr = mint.clone();
        wrong_ptr[238..270].copy_from_slice(&[8u8; 32]);
        assert!(verify_position_mint(&wrong_ptr, &mint_key, &auth).is_err());
        // R20-1: a MetadataPointer whose UPDATE authority (bytes 206..238) is an attacker
        // key is refused — the mint creator must not keep the right to re-aim the pointer at
        // spoofed metadata after the position opens. (t22_mint's baseline `mint` has a zero /
        // None pointer authority, already accepted at the top of this test.)
        let mut attacker_ptr_auth = mint.clone();
        attacker_ptr_auth[206..238].copy_from_slice(&[0xABu8; 32]);
        assert!(verify_position_mint(&attacker_ptr_auth, &mint_key, &auth).is_err());
        // The position PDA (expected_authority) as the pointer authority is accepted.
        let mut program_ptr_auth = mint.clone();
        program_ptr_auth[206..238].copy_from_slice(&auth);
        assert!(verify_position_mint(&program_ptr_auth, &mint_key, &auth).is_ok());
        // A non-whitelisted extension (PermanentDelegate = 12) refused.
        let mut delegated = t22_mint(&auth, &mint_key);
        delegated.extend_from_slice(&12u16.to_le_bytes());
        delegated.extend_from_slice(&32u16.to_le_bytes());
        delegated.extend_from_slice(&[6u8; 32]);
        assert!(verify_position_mint(&delegated, &mint_key, &auth).is_err());
        // Missing MintCloseAuthority refused (burn could never reclaim rent).
        let mut no_close = vec![0u8; 270];
        no_close[0..4].copy_from_slice(&1u32.to_le_bytes());
        no_close[4..36].copy_from_slice(&auth);
        no_close[45] = 1;
        no_close[165] = 1;
        no_close[166..168].copy_from_slice(&18u16.to_le_bytes());
        no_close[168..170].copy_from_slice(&64u16.to_le_bytes());
        no_close[202..234].copy_from_slice(&mint_key);
        assert!(verify_position_mint(&no_close, &mint_key, &auth).is_err());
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
