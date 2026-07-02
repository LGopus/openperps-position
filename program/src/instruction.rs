//! Instruction set. Three groups:
//!
//! - Launch lifecycle (creator-gated setup proxies + the permissionless sweep
//!   + the slot-gated reclaim). The launch PDA is the OpenPerps market
//!   authority, so these proxies are the COMPLETE list of authority powers
//!   that exist for a passbook market. Anything not listed here cannot happen.
//! - Passbook positions: open (mint the 1-of-1 NFT, deposit, place the order)
//!   and burn-to-close (flatten, settle, withdraw to the holder, burn).
//!
//! Every payload is a fixed little-endian layout, unpacked with the same
//! offset-exact style as the upstream OpenPerps program.

use crate::error::PassbookError;

pub mod tag {
    pub const INIT_LAUNCH: u8 = 0;
    pub const PROXY_INIT_MARKET: u8 = 1;
    pub const PROXY_CREATE_VAULT: u8 = 2;
    pub const PROXY_CREATE_HOUSE_VAULT: u8 = 3;
    pub const PROXY_SET_ORACLE_AUTHORITY: u8 = 4;
    pub const PROXY_ACTIVATE_MARKET: u8 = 5;
    pub const PROXY_SET_RISK_CONFIG: u8 = 6;
    pub const PROXY_SET_DEX_POOL: u8 = 7;
    pub const SWEEP_TO_HOUSE: u8 = 8;
    pub const RECLAIM_HOUSE: u8 = 9;
    pub const OPEN_PASSBOOK: u8 = 10;
    pub const CLOSE_PASSBOOK: u8 = 11;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassbookInstruction {
    /// Record a launch: bind (OpenPerps program, market, mint, escrow,
    /// creator, reclaim policy) into the `[LAUNCH_SEED, market]` PDA and
    /// create that account. The escrow must be the launch PDA's associated
    /// token account for the mint, which is exactly where an external lock
    /// platform (e.g. Streamflow) streams the committed allocation.
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA (uninitialized)
    ///   1. `[signer, writable]` creator (pays rent, recorded)
    ///   2. `[]`                 token mint (coin-margin collateral)
    ///   3. `[]`                 escrow: ATA(launch PDA, mint), must exist
    ///   4. `[]`                 the OpenPerps program (executable)
    ///   5. `[]`                 system program
    InitLaunch {
        market: [u8; 32],
        reclaim_slot: u64,
        launch_bump: u8,
        escrow_bump: u8,
    },
    /// CPI OpenPerps `InitMarket` with the launch PDA as authority. The
    /// template is enforced here, not left to the caller: base mint == quote
    /// mint == the launch mint (coin-margin, which the OpenPerps program then
    /// forces to its VOLATILE tier) and a MANUAL oracle (a fresh token has no
    /// deep pool; graduate later via `ProxySetDexPool`).
    ///
    /// Accounts:
    ///   0. `[]`                 launch PDA
    ///   1. `[signer]`           creator
    ///   2. `[writable]`         market account (pre-created, owned by OpenPerps)
    ///   3. `[]`                 token mint (== launch.mint)
    ///   4. `[]`                 the OpenPerps program
    ProxyInitMarket {
        market_group_id: [u8; 32],
        asset_slot_capacity: u32,
        vault_bump: u8,
        risk_tier: u8,
    },
    /// CPI OpenPerps `CreateVault` (launch PDA signs + pays rent; the ix tops
    /// the PDA up from the creator first when `fund_lamports > 0`).
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA (receives rent lamports)
    ///   1. `[signer, writable]` creator (funds the PDA)
    ///   2. `[]`                 market account
    ///   3. `[writable]`         vault PDA of OpenPerps `[VAULT_SEED, market]`
    ///   4. `[]`                 token mint
    ///   5. `[]`                 system program
    ///   6. `[]`                 token program
    ///   7. `[]`                 the OpenPerps program
    ProxyCreateVault { fund_lamports: u64 },
    /// CPI OpenPerps `CreateHouseVault`.
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA
    ///   1. `[signer, writable]` creator
    ///   2. `[writable]`         market account
    ///   3. `[writable]`         house portfolio PDA `[HOUSE_SEED, market]`
    ///   4. `[]`                 system program
    ///   5. `[]`                 the OpenPerps program
    ProxyCreateHouseVault { house_bump: u8, fund_lamports: u64 },
    /// CPI OpenPerps `SetOracleAuthority`: bind the relayer key that keeps the
    /// MANUAL mark alive. This power is visible on-chain and surfaced by the
    /// SDK trust report; graduating to a DEX oracle removes it from pricing.
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA
    ///   1. `[signer, writable]` creator
    ///   2. `[writable]`         oracle-authority PDA `[ORACLE_SEED, market]`
    ///   3. `[]`                 market account
    ///   4. `[]`                 system program
    ///   5. `[]`                 the OpenPerps program
    ProxySetOracleAuthority {
        new_authority: [u8; 32],
        bump: u8,
        fund_lamports: u64,
    },
    /// CPI OpenPerps `ActivateMarket` at the launch price.
    ///
    /// Accounts:
    ///   0. `[]`                 launch PDA
    ///   1. `[signer]`           creator
    ///   2. `[writable]`         market account
    ///   3. `[]`                 the OpenPerps program
    ProxyActivateMarket { asset_index: u32, price: u64 },
    /// CPI OpenPerps `SetRiskConfig`: the coin-margin safety profile (House OI
    /// cap, per-wallet position cap, stale-mark pause, dynamic spread).
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA
    ///   1. `[signer, writable]` creator
    ///   2. `[writable]`         risk-config PDA `[RISK_CFG_SEED, market]`
    ///   3. `[]`                 market account
    ///   4. `[]`                 system program
    ///   5. `[]`                 the OpenPerps program
    ProxySetRiskConfig {
        oi_multiplier_bps: u64,
        max_base_position_per_wallet: u128,
        max_staleness_pause_slots: u64,
        impact_k_bps: u64,
        skew_k_bps: u64,
        max_spread_bps: u64,
        bump: u8,
        fund_lamports: u64,
    },
    /// CPI OpenPerps `SetDexPool`: graduate the oracle from MANUAL to the
    /// verifiable DEX-EWMA crank (a one-way ratchet upstream). For a USD mark
    /// the pinned pool must quote in the 6-decimal USD collateral.
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA
    ///   1. `[signer, writable]` creator
    ///   2. `[writable]`         dex-pool PDA `[DEXPOOL_SEED, market]`
    ///   3. `[]`                 market account
    ///   4. `[]`                 system program
    ///   5. `[]`                 the OpenPerps program
    ProxySetDexPool {
        base_vault: [u8; 32],
        quote_vault: [u8; 32],
        base_decimals: u8,
        min_quote_depth: u64,
        bump: u8,
        fund_lamports: u64,
    },
    /// PERMISSIONLESS: move the escrow's full balance into the House via
    /// OpenPerps `FundHouseVault` (launch PDA signs as market authority).
    /// Anyone can crank; the lock platform streams into the escrow and any
    /// keeper, the creator, or a stranger pushes it onward. Tokens never take
    /// any other path into the House of a passbook market.
    ///
    /// Accounts:
    ///   0. `[writable]`         launch PDA
    ///   1. `[writable]`         escrow (== launch.escrow)
    ///   2. `[writable]`         market account
    ///   3. `[writable]`         house portfolio PDA
    ///   4. `[writable]`         vault token account
    ///   5. `[]`                 token program
    ///   6. `[]`                 the OpenPerps program
    SweepToHouse,
    /// Creator exit, honest and slot-gated: CPI OpenPerps
    /// `WithdrawHouseVault` after `reclaim_slot` (recorded immutably at
    /// `InitLaunch`; 0 means never). The upstream engine additionally refuses
    /// while any position is open, and the upstream HLP / house-lock guards
    /// still apply. This is the ONLY value exit the authority has.
    ///
    /// Accounts:
    ///   0. `[]`                 launch PDA
    ///   1. `[signer]`           creator
    ///   2. `[writable]`         market account
    ///   3. `[writable]`         house portfolio PDA
    ///   4. `[writable]`         vault token account
    ///   5. `[writable]`         creator's token account (destination)
    ///   6. `[]`                 token program
    ///   7. `[]`                 HLP config PDA `[HLP_SEED, market]`
    ///   8. `[]`                 house lock PDA `[HOUSE_LOCK_SEED, market]`
    ///   9. `[]`                 the OpenPerps program
    ReclaimHouse { amount: u128 },
    /// Open a position as a bearer passbook: verify the fresh 1-of-1 NFT
    /// mint, mint it to the holder, fix the supply, create the PDA-owned
    /// portfolio, deposit the collateral, place the order. After this
    /// instruction the NFT is the position; the wallet that holds it holds
    /// the trade.
    ///
    /// Accounts:
    ///   0. `[]`                 launch PDA
    ///   1. `[writable]`         market account
    ///   2. `[writable]`         house portfolio PDA
    ///   3. `[writable]`         portfolio PDA of OpenPerps
    ///                            `[PORTFOLIO_SEED, position PDA, market]`
    ///   4. `[writable]`         position PDA `[PASSBOOK_SEED, nft_mint]`
    ///                            (pre-funded with the portfolio rent)
    ///   5. `[writable]`         passbook NFT mint (fresh, authority = position PDA)
    ///   6. `[signer, writable]` holder
    ///   7. `[writable]`         holder's NFT token account
    ///   8. `[writable]`         position collateral token account
    ///                            (owned by the position PDA, pre-funded)
    ///   9. `[writable]`         vault token account
    ///  10. `[]`                 token program
    ///  11. `[]`                 system program
    ///  12. `[]`                 the OpenPerps program
    ///  13. `[]`                 house-cap PDA
    ///  14. `[]`                 fee-config PDA
    ///  15. `[]`                 risk-config PDA
    OpenPassbook {
        side: u8,
        asset_index: u32,
        size_q: u128,
        exec_price: u64,
        fee_bps: u64,
        deposit_amount: u128,
        position_bump: u8,
        portfolio_bump: u8,
    },
    /// Burn-to-close: prove passbook holdership, flatten the position (engine
    /// enforces the flatten is real: `Withdraw` refuses while any leg is
    /// open), settle PnL, pay principal plus PnL out to the holder, burn the
    /// passbook. Works with nothing but this program and the OpenPerps
    /// deployment: no website, keeper, or creator required.
    ///
    /// `size_q == 0` skips the flatten (already flat, e.g. liquidated);
    /// `withdraw_amount == 0` skips the payout (nothing left).
    ///
    /// Accounts:
    ///   0. `[]`                 launch PDA
    ///   1. `[writable]`         market account
    ///   2. `[writable]`         house portfolio PDA
    ///   3. `[writable]`         portfolio PDA
    ///   4. `[]`                 position PDA `[PASSBOOK_SEED, nft_mint]`
    ///   5. `[writable]`         passbook NFT mint
    ///   6. `[signer]`           holder
    ///   7. `[writable]`         holder's NFT token account (burned from)
    ///   8. `[writable]`         vault token account
    ///   9. `[writable]`         holder's collateral token account (payout)
    ///  10. `[]`                 token program
    ///  11. `[]`                 the OpenPerps program
    ///  12. `[]`                 house-cap PDA
    ///  13. `[]`                 fee-config PDA
    ///  14. `[]`                 risk-config PDA
    ClosePassbook {
        side: u8,
        asset_index: u32,
        size_q: u128,
        exec_price: u64,
        fee_bps: u64,
        withdraw_amount: u128,
        position_bump: u8,
    },
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, PassbookError> {
    data.get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or(PassbookError::InvalidInstructionData)
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, PassbookError> {
    data.get(offset..offset + 8)
        .and_then(|s| s.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or(PassbookError::InvalidInstructionData)
}

fn read_u128(data: &[u8], offset: usize) -> Result<u128, PassbookError> {
    data.get(offset..offset + 16)
        .and_then(|s| s.try_into().ok())
        .map(u128::from_le_bytes)
        .ok_or(PassbookError::InvalidInstructionData)
}

fn read_u8(data: &[u8], offset: usize) -> Result<u8, PassbookError> {
    data.get(offset)
        .copied()
        .ok_or(PassbookError::InvalidInstructionData)
}

fn read_pubkey(data: &[u8], offset: usize) -> Result<[u8; 32], PassbookError> {
    data.get(offset..offset + 32)
        .and_then(|s| s.try_into().ok())
        .ok_or(PassbookError::InvalidInstructionData)
}

impl PassbookInstruction {
    pub fn unpack(data: &[u8]) -> Result<Self, PassbookError> {
        let (&tag, rest) = data
            .split_first()
            .ok_or(PassbookError::InvalidInstruction)?;
        match tag {
            tag::INIT_LAUNCH => Ok(Self::InitLaunch {
                market: read_pubkey(rest, 0)?,
                reclaim_slot: read_u64(rest, 32)?,
                launch_bump: read_u8(rest, 40)?,
                escrow_bump: read_u8(rest, 41)?,
            }),
            tag::PROXY_INIT_MARKET => Ok(Self::ProxyInitMarket {
                market_group_id: read_pubkey(rest, 0)?,
                asset_slot_capacity: read_u32(rest, 32)?,
                vault_bump: read_u8(rest, 36)?,
                risk_tier: read_u8(rest, 37)?,
            }),
            tag::PROXY_CREATE_VAULT => Ok(Self::ProxyCreateVault {
                fund_lamports: read_u64(rest, 0)?,
            }),
            tag::PROXY_CREATE_HOUSE_VAULT => Ok(Self::ProxyCreateHouseVault {
                house_bump: read_u8(rest, 0)?,
                fund_lamports: read_u64(rest, 1)?,
            }),
            tag::PROXY_SET_ORACLE_AUTHORITY => Ok(Self::ProxySetOracleAuthority {
                new_authority: read_pubkey(rest, 0)?,
                bump: read_u8(rest, 32)?,
                fund_lamports: read_u64(rest, 33)?,
            }),
            tag::PROXY_ACTIVATE_MARKET => Ok(Self::ProxyActivateMarket {
                asset_index: read_u32(rest, 0)?,
                price: read_u64(rest, 4)?,
            }),
            tag::PROXY_SET_RISK_CONFIG => Ok(Self::ProxySetRiskConfig {
                oi_multiplier_bps: read_u64(rest, 0)?,
                max_base_position_per_wallet: read_u128(rest, 8)?,
                max_staleness_pause_slots: read_u64(rest, 24)?,
                impact_k_bps: read_u64(rest, 32)?,
                skew_k_bps: read_u64(rest, 40)?,
                max_spread_bps: read_u64(rest, 48)?,
                bump: read_u8(rest, 56)?,
                fund_lamports: read_u64(rest, 57)?,
            }),
            tag::PROXY_SET_DEX_POOL => Ok(Self::ProxySetDexPool {
                base_vault: read_pubkey(rest, 0)?,
                quote_vault: read_pubkey(rest, 32)?,
                base_decimals: read_u8(rest, 64)?,
                min_quote_depth: read_u64(rest, 65)?,
                bump: read_u8(rest, 73)?,
                fund_lamports: read_u64(rest, 74)?,
            }),
            tag::SWEEP_TO_HOUSE => Ok(Self::SweepToHouse),
            tag::RECLAIM_HOUSE => Ok(Self::ReclaimHouse {
                amount: read_u128(rest, 0)?,
            }),
            tag::OPEN_PASSBOOK => Ok(Self::OpenPassbook {
                side: read_u8(rest, 0)?,
                asset_index: read_u32(rest, 1)?,
                size_q: read_u128(rest, 5)?,
                exec_price: read_u64(rest, 21)?,
                fee_bps: read_u64(rest, 29)?,
                deposit_amount: read_u128(rest, 37)?,
                position_bump: read_u8(rest, 53)?,
                portfolio_bump: read_u8(rest, 54)?,
            }),
            tag::CLOSE_PASSBOOK => Ok(Self::ClosePassbook {
                side: read_u8(rest, 0)?,
                asset_index: read_u32(rest, 1)?,
                size_q: read_u128(rest, 5)?,
                exec_price: read_u64(rest, 21)?,
                fee_bps: read_u64(rest, 29)?,
                withdraw_amount: read_u128(rest, 37)?,
                position_bump: read_u8(rest, 53)?,
            }),
            _ => Err(PassbookError::InvalidInstruction),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpack_init_launch() {
        let mut data = vec![tag::INIT_LAUNCH];
        data.extend_from_slice(&[7u8; 32]);
        data.extend_from_slice(&9_999u64.to_le_bytes());
        data.push(255);
        data.push(254);
        assert_eq!(
            PassbookInstruction::unpack(&data).unwrap(),
            PassbookInstruction::InitLaunch {
                market: [7u8; 32],
                reclaim_slot: 9_999,
                launch_bump: 255,
                escrow_bump: 254,
            }
        );
    }

    #[test]
    fn unpack_open_passbook() {
        let mut data = vec![tag::OPEN_PASSBOOK, 1];
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&1_000_000u128.to_le_bytes());
        data.extend_from_slice(&123u64.to_le_bytes());
        data.extend_from_slice(&5u64.to_le_bytes());
        data.extend_from_slice(&777u128.to_le_bytes());
        data.push(250);
        data.push(249);
        assert_eq!(
            PassbookInstruction::unpack(&data).unwrap(),
            PassbookInstruction::OpenPassbook {
                side: 1,
                asset_index: 3,
                size_q: 1_000_000,
                exec_price: 123,
                fee_bps: 5,
                deposit_amount: 777,
                position_bump: 250,
                portfolio_bump: 249,
            }
        );
    }

    #[test]
    fn unpack_close_passbook() {
        let mut data = vec![tag::CLOSE_PASSBOOK, 0];
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&42u128.to_le_bytes());
        data.extend_from_slice(&100u64.to_le_bytes());
        data.extend_from_slice(&1u64.to_le_bytes());
        data.extend_from_slice(&55u128.to_le_bytes());
        data.push(248);
        assert_eq!(
            PassbookInstruction::unpack(&data).unwrap(),
            PassbookInstruction::ClosePassbook {
                side: 0,
                asset_index: 0,
                size_q: 42,
                exec_price: 100,
                fee_bps: 1,
                withdraw_amount: 55,
                position_bump: 248,
            }
        );
    }

    #[test]
    fn truncated_payloads_rejected() {
        assert!(PassbookInstruction::unpack(&[]).is_err());
        assert!(PassbookInstruction::unpack(&[tag::INIT_LAUNCH, 1, 2]).is_err());
        assert!(PassbookInstruction::unpack(&[tag::RECLAIM_HOUSE]).is_err());
        assert!(PassbookInstruction::unpack(&[99]).is_err());
    }

    /// The proxy payloads must stay byte-compatible with the upstream
    /// OpenPerps instruction set they are re-encoded into.
    #[test]
    fn upstream_tags_pinned() {
        use openperps_program::instruction::tag as op;
        assert_eq!(op::INIT_MARKET, 0);
        assert_eq!(op::INIT_PORTFOLIO, 1);
        assert_eq!(op::DEPOSIT, 2);
        assert_eq!(op::ACTIVATE_MARKET, 3);
        assert_eq!(op::CREATE_VAULT, 6);
        assert_eq!(op::WITHDRAW, 7);
        assert_eq!(op::CREATE_HOUSE_VAULT, 11);
        assert_eq!(op::FUND_HOUSE_VAULT, 12);
        assert_eq!(op::WITHDRAW_HOUSE_VAULT, 13);
        assert_eq!(op::PLACE_ORDER, 14);
        assert_eq!(op::SETTLE_PNL, 20);
        assert_eq!(op::SET_ORACLE_AUTHORITY, 21);
        assert_eq!(op::SET_DEX_POOL, 24);
        assert_eq!(op::SET_RISK_CONFIG, 41);
    }
}
