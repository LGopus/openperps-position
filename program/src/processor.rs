//! Instruction handlers.
//!
//! Authorization model, in one paragraph: the launch PDA `[LAUNCH_SEED,
//! market]` IS the OpenPerps market authority and every position owner is a
//! `[POSITION_SEED, nft_mint]` PDA, so no human key can touch a position
//! market except through the handlers in this file. Creator-gated handlers
//! configure the market (and are all visible, typed, and re-encoded here, so
//! nothing else can be smuggled through the PDA's signature). `SweepToHouse`
//! is permissionless. `ReclaimHouse` is the single, slot-gated value exit.
//! The position pair (`OpenPosition` / `ClosePosition`) is holder-gated by
//! possession of the NFT alone.

use pinocchio::{
    account_info::AccountInfo,
    cpi::{invoke, invoke_signed},
    instruction::{AccountMeta, Instruction, Seed, Signer},
    pubkey::{create_program_address, Pubkey},
    sysvars::{clock::Clock, rent::Rent, Sysvar},
    ProgramResult,
};


use crate::error::PositionError;
use crate::instruction::PositionInstruction;
use crate::opcpi;
use crate::opcpi::system_create_account;
use crate::state::{
    add_swept_total, init_launch_buffer, launch_of, token_account_amount, token_account_mint,
    token_account_owner, verify_position_mint, Launch, LAUNCH_SEED, LAUNCH_SIZE, PORTFOLIO_SEED,
    POSITION_SEED, STATE_SEED,
};

pub fn process_instruction(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    instruction_data: &[u8],
) -> ProgramResult {
    match PositionInstruction::unpack(instruction_data)? {
        PositionInstruction::InitLaunch {
            market,
            reclaim_slot,
            state_bump,
            authority_bump,
            escrow_bump,
        } => process_init_launch(
            program_id,
            accounts,
            market,
            reclaim_slot,
            state_bump,
            authority_bump,
            escrow_bump,
        ),
        PositionInstruction::ProxyInitMarket {
            market_group_id,
            asset_slot_capacity,
            vault_bump,
            risk_tier,
        } => process_proxy_init_market(
            program_id,
            accounts,
            market_group_id,
            asset_slot_capacity,
            vault_bump,
            risk_tier,
        ),
        PositionInstruction::ProxyCreateVault { fund_lamports } => {
            process_proxy_create_vault(program_id, accounts, fund_lamports)
        }
        PositionInstruction::ProxyCreateHouseVault {
            house_bump,
            fund_lamports,
        } => process_proxy_create_house_vault(program_id, accounts, house_bump, fund_lamports),
        PositionInstruction::ProxySetOracleAuthority {
            new_authority,
            bump,
            fund_lamports,
        } => process_proxy_set_oracle_authority(program_id, accounts, new_authority, bump, fund_lamports),
        PositionInstruction::ProxyActivateMarket { asset_index, price } => {
            process_proxy_activate_market(program_id, accounts, asset_index, price)
        }
        PositionInstruction::ProxySetRiskConfig {
            oi_multiplier_bps,
            max_base_position_per_wallet,
            max_staleness_pause_slots,
            impact_k_bps,
            skew_k_bps,
            max_spread_bps,
            bump,
            fund_lamports,
        } => process_proxy_set_risk_config(
            program_id,
            accounts,
            oi_multiplier_bps,
            max_base_position_per_wallet,
            max_staleness_pause_slots,
            impact_k_bps,
            skew_k_bps,
            max_spread_bps,
            bump,
            fund_lamports,
        ),
        PositionInstruction::ProxySetDexPool {
            base_vault,
            quote_vault,
            base_decimals,
            min_quote_depth,
            bump,
            fund_lamports,
        } => process_proxy_set_dex_pool(
            program_id,
            accounts,
            base_vault,
            quote_vault,
            base_decimals,
            min_quote_depth,
            bump,
            fund_lamports,
        ),
        PositionInstruction::SweepToHouse => process_sweep_to_house(program_id, accounts),
        PositionInstruction::ReclaimHouse { amount } => {
            process_reclaim_house(program_id, accounts, amount)
        }
        PositionInstruction::OpenPosition {
            side,
            asset_index,
            size_q,
            exec_price,
            fee_bps,
            deposit_amount,
            position_bump,
            portfolio_bump,
        } => process_open_position(
            program_id,
            accounts,
            side,
            asset_index,
            size_q,
            exec_price,
            fee_bps,
            deposit_amount,
            position_bump,
            portfolio_bump,
        ),
        PositionInstruction::ClosePosition {
            side,
            asset_index,
            size_q,
            exec_price,
            fee_bps,
            withdraw_amount,
            position_bump,
        } => process_close_position(
            program_id,
            accounts,
            side,
            asset_index,
            size_q,
            exec_price,
            fee_bps,
            withdraw_amount,
            position_bump,
        ),
    }
}

// ---------- shared guards ----------

/// Load and validate a `Launch` account: owned by this program, discriminator
/// + version intact. Returns a copied view (no live borrow held).
fn load_launch(program_id: &Pubkey, launch: &AccountInfo) -> Result<Launch, PositionError> {
    if unsafe { launch.owner() } != program_id {
        return Err(PositionError::InvalidAccountOwner);
    }
    let l = {
        let data = launch
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        launch_of(&data)?
    };
    let derived = create_program_address(
        &[STATE_SEED, l.market.as_ref(), &[l.state_bump]],
        program_id,
    )
    .map_err(|_| PositionError::InvalidAccountData)?;
    if *launch.key() != derived {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(l)
}

/// The data-free authority PDA `[LAUNCH_SEED, market]` every launch-scoped
/// CPI signs as. Its derivation is re-checked on every call.
fn require_authority(
    program_id: &Pubkey,
    l: &Launch,
    authority: &AccountInfo,
) -> Result<(), PositionError> {
    let derived = create_program_address(
        &[LAUNCH_SEED, l.market.as_ref(), &[l.authority_bump]],
        program_id,
    )
    .map_err(|_| PositionError::InvalidAccountData)?;
    if *authority.key() != derived {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(())
}

/// A `[seed, market, bump]` PDA of this program must match `key`.
fn verify_market_pda(
    program_id: &Pubkey,
    seed: &[u8],
    key: &Pubkey,
    market: &[u8; 32],
    bump: u8,
) -> Result<(), PositionError> {
    let derived = create_program_address(&[seed, market.as_ref(), &[bump]], program_id)
        .map_err(|_| PositionError::InvalidAccountData)?;
    if *key != derived {
        return Err(PositionError::InvalidAccountData);
    }
    Ok(())
}

/// Bind the three identities every launch-scoped call must agree on: the
/// market account, the OpenPerps program account, and (implicitly, via the
/// recorded state) the mint + escrow. The program account is also required to
/// be executable so a data account can never impersonate it.
fn require_bindings(
    launch: &Launch,
    market: &AccountInfo,
    openperps_program: &AccountInfo,
) -> Result<(), PositionError> {
    if *market.key() != launch.market {
        return Err(PositionError::LaunchBindingMismatch);
    }
    if *openperps_program.key() != launch.openperps_program || !openperps_program.executable() {
        return Err(PositionError::LaunchBindingMismatch);
    }
    Ok(())
}

fn require_creator(launch: &Launch, creator: &AccountInfo) -> Result<(), PositionError> {
    if !creator.is_signer() {
        return Err(PositionError::MissingRequiredSignature);
    }
    if *creator.key() != launch.creator {
        return Err(PositionError::NotLaunchCreator);
    }
    Ok(())
}

/// Top the launch PDA up with lamports from the creator (rent for accounts
/// the PDA pays for in the upstream CPI). Explicit and bounded by the caller.
fn fund_pda(creator: &AccountInfo, pda: &AccountInfo, lamports: u64) -> ProgramResult {
    if lamports > 0 {
        opcpi::system_transfer(creator, pda, lamports)?;
    }
    Ok(())
}

// ---------- InitLaunch ----------

#[allow(clippy::too_many_arguments)]
fn process_init_launch(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    market: [u8; 32],
    reclaim_slot: u64,
    state_bump: u8,
    authority_bump: u8,
    escrow_bump: u8,
) -> ProgramResult {
    let [launch, launch_authority, creator, mint, escrow, openperps_program, _system_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    if !creator.is_signer() {
        return Err(PositionError::MissingRequiredSignature.into());
    }
    verify_market_pda(program_id, STATE_SEED, launch.key(), &market, state_bump)?;
    verify_market_pda(program_id, LAUNCH_SEED, launch_authority.key(), &market, authority_bump)?;
    if !openperps_program.executable() {
        return Err(PositionError::LaunchBindingMismatch.into());
    }
    if unsafe { mint.owner() } != &opcpi::TOKEN_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }

    // The escrow must be the launch PDA's associated token account for the
    // mint: the exact address an external lock platform (Streamflow etc.)
    // streams into when the recipient is the launch PDA. Verified by
    // derivation AND by its recorded mint/owner fields.
    let derived_escrow = create_program_address(
        &[
            launch_authority.key().as_ref(),
            opcpi::TOKEN_PROGRAM_ID.as_ref(),
            mint.key().as_ref(),
            &[escrow_bump],
        ],
        &opcpi::ATA_PROGRAM_ID,
    )
    .map_err(|_| PositionError::InvalidAccountData)?;
    if *escrow.key() != derived_escrow {
        return Err(PositionError::InvalidAccountData.into());
    }
    if unsafe { escrow.owner() } != &opcpi::TOKEN_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }
    {
        let e = escrow
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        if token_account_mint(&e)? != *mint.key()
            || token_account_owner(&e)? != *launch_authority.key()
        {
            return Err(PositionError::InvalidAccountData.into());
        }
    }

    // Create + initialize the launch account (the PDA signs its own creation).
    let rent = Rent::get()?;
    let lamports = rent.minimum_balance(LAUNCH_SIZE);
    let bump_arr = [state_bump];
    let seeds = [
        Seed::from(STATE_SEED),
        Seed::from(market.as_ref()),
        Seed::from(bump_arr.as_ref()),
    ];
    let signer = Signer::from(seeds.as_ref());
    system_create_account(creator, launch, lamports, LAUNCH_SIZE as u64, program_id, &[signer])?;

    let now_slot = Clock::get()?.slot;
    let mut buf = launch
        .try_borrow_mut_data()
        .map_err(|_| PositionError::InvalidAccountData)?;
    init_launch_buffer(
        &mut buf,
        state_bump,
        authority_bump,
        openperps_program.key(),
        &market,
        mint.key(),
        escrow.key(),
        creator.key(),
        reclaim_slot,
        now_slot,
    )?;
    Ok(())
}

// ---------- creator-gated authority proxies ----------

/// Invoke an OpenPerps instruction with the launch PDA signing as the market
/// authority. `metas`/`infos` come from the caller; the DATA always comes
/// from our own typed encoders.
fn invoke_as_launch<const N: usize>(
    launch: &Launch,
    ix_data: &[u8],
    metas: &[AccountMeta],
    infos: &[&AccountInfo; N],
) -> ProgramResult {
    let bump_arr = [launch.authority_bump];
    let seeds = [
        Seed::from(LAUNCH_SEED),
        Seed::from(launch.market.as_ref()),
        Seed::from(bump_arr.as_ref()),
    ];
    let signer = Signer::from(seeds.as_ref());
    let ix = Instruction {
        program_id: &launch.openperps_program,
        data: ix_data,
        accounts: metas,
    };
    invoke_signed::<N>(&ix, infos, &[signer])
}

fn process_proxy_init_market(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    market_group_id: [u8; 32],
    asset_slot_capacity: u32,
    vault_bump: u8,
    risk_tier: u8,
) -> ProgramResult {
    let [launch, launch_authority, creator, market, mint, openperps_program, ..] = accounts else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;
    if *mint.key() != l.mint {
        return Err(PositionError::LaunchBindingMismatch.into());
    }

    // The template is enforced HERE: coin-margin (base == quote == the launch
    // mint) and a MANUAL oracle. The upstream program then forces coin-margin
    // markets onto its VOLATILE risk tier regardless of `risk_tier`.
    let data = opcpi::encode_init_market(
        &market_group_id,
        asset_slot_capacity,
        vault_bump,
        &l.mint,
        0, // ORACLE_KIND_MANUAL
        &[0u8; 32],
        &[0u8; 32],
        risk_tier,
    );
    let metas = [
        AccountMeta::new(market.key(), true, false),
        AccountMeta::readonly_signer(launch_authority.key()),
        AccountMeta::readonly(mint.key()),
    ];
    invoke_as_launch::<3>(&l, &data, &metas, &[market, launch_authority, mint])
}

fn process_proxy_create_vault(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    fund_lamports: u64,
) -> ProgramResult {
    let [launch, launch_authority, creator, market, vault, mint, system_program, token_program, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;
    if *mint.key() != l.mint {
        return Err(PositionError::LaunchBindingMismatch.into());
    }
    fund_pda(creator, launch_authority, fund_lamports)?;

    let data = opcpi::encode_create_vault();
    let metas = [
        AccountMeta::readonly(market.key()),
        AccountMeta::new(launch_authority.key(), true, true),
        AccountMeta::new(vault.key(), true, false),
        AccountMeta::readonly(mint.key()),
        AccountMeta::readonly(system_program.key()),
        AccountMeta::readonly(token_program.key()),
    ];
    invoke_as_launch::<6>(
        &l,
        &data,
        &metas,
        &[market, launch_authority, vault, mint, system_program, token_program],
    )
}

fn process_proxy_create_house_vault(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    house_bump: u8,
    fund_lamports: u64,
) -> ProgramResult {
    let [launch, launch_authority, creator, market, house_portfolio, system_program, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;
    fund_pda(creator, launch_authority, fund_lamports)?;

    let data = opcpi::encode_create_house_vault(house_bump);
    let metas = [
        AccountMeta::new(market.key(), true, false),
        AccountMeta::new(launch_authority.key(), true, true),
        AccountMeta::new(house_portfolio.key(), true, false),
        AccountMeta::readonly(system_program.key()),
    ];
    invoke_as_launch::<4>(
        &l,
        &data,
        &metas,
        &[market, launch_authority, house_portfolio, system_program],
    )
}

fn process_proxy_set_oracle_authority(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    new_authority: [u8; 32],
    bump: u8,
    fund_lamports: u64,
) -> ProgramResult {
    let [launch, launch_authority, creator, oracle_pda, market, system_program, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;
    fund_pda(creator, launch_authority, fund_lamports)?;

    let data = opcpi::encode_set_oracle_authority(&new_authority, bump);
    let metas = [
        AccountMeta::new(oracle_pda.key(), true, false),
        AccountMeta::readonly(market.key()),
        AccountMeta::new(launch_authority.key(), true, true),
        AccountMeta::readonly(system_program.key()),
    ];
    invoke_as_launch::<4>(
        &l,
        &data,
        &metas,
        &[oracle_pda, market, launch_authority, system_program],
    )
}

fn process_proxy_activate_market(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    asset_index: u32,
    price: u64,
) -> ProgramResult {
    let [launch, launch_authority, creator, market, openperps_program, ..] = accounts else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;

    let data = opcpi::encode_activate_market(asset_index, price);
    let metas = [
        AccountMeta::new(market.key(), true, false),
        AccountMeta::readonly_signer(launch_authority.key()),
    ];
    invoke_as_launch::<2>(&l, &data, &metas, &[market, launch_authority])
}

#[allow(clippy::too_many_arguments)]
fn process_proxy_set_risk_config(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    oi_multiplier_bps: u64,
    max_base_position_per_wallet: u128,
    max_staleness_pause_slots: u64,
    impact_k_bps: u64,
    skew_k_bps: u64,
    max_spread_bps: u64,
    bump: u8,
    fund_lamports: u64,
) -> ProgramResult {
    let [launch, launch_authority, creator, risk_pda, market, system_program, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;
    fund_pda(creator, launch_authority, fund_lamports)?;

    let data = opcpi::encode_set_risk_config(
        oi_multiplier_bps,
        max_base_position_per_wallet,
        max_staleness_pause_slots,
        impact_k_bps,
        skew_k_bps,
        max_spread_bps,
        bump,
    );
    let metas = [
        AccountMeta::new(risk_pda.key(), true, false),
        AccountMeta::readonly(market.key()),
        AccountMeta::new(launch_authority.key(), true, true),
        AccountMeta::readonly(system_program.key()),
    ];
    invoke_as_launch::<4>(
        &l,
        &data,
        &metas,
        &[risk_pda, market, launch_authority, system_program],
    )
}

#[allow(clippy::too_many_arguments)]
fn process_proxy_set_dex_pool(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    base_vault: [u8; 32],
    quote_vault: [u8; 32],
    base_decimals: u8,
    min_quote_depth: u64,
    bump: u8,
    fund_lamports: u64,
) -> ProgramResult {
    let [launch, launch_authority, creator, dexpool_pda, market, system_program, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;
    fund_pda(creator, launch_authority, fund_lamports)?;

    let data = opcpi::encode_set_dex_pool(&base_vault, &quote_vault, base_decimals, min_quote_depth, bump);
    let metas = [
        AccountMeta::new(dexpool_pda.key(), true, false),
        AccountMeta::readonly(market.key()),
        AccountMeta::new(launch_authority.key(), true, true),
        AccountMeta::readonly(system_program.key()),
    ];
    invoke_as_launch::<4>(
        &l,
        &data,
        &metas,
        &[dexpool_pda, market, launch_authority, system_program],
    )
}

// ---------- SweepToHouse (permissionless) ----------

fn process_sweep_to_house(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let [launch, launch_authority, escrow, market, house_portfolio, vault_token, token_program, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_bindings(&l, market, openperps_program)?;
    if *escrow.key() != l.escrow {
        return Err(PositionError::LaunchBindingMismatch.into());
    }

    let amount = {
        let e = escrow
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        token_account_amount(&e)?
    };
    if amount == 0 {
        return Err(PositionError::NothingToSweep.into());
    }

    // FundHouseVault, with the launch PDA as the (only possible) authority.
    // The upstream handler pins the vault + house to the market's own records.
    let data = opcpi::encode_fund_house_vault(amount as u128);
    let metas = [
        AccountMeta::new(market.key(), true, false),
        AccountMeta::new(house_portfolio.key(), true, false),
        AccountMeta::readonly_signer(launch_authority.key()),
        AccountMeta::new(escrow.key(), true, false),
        AccountMeta::new(vault_token.key(), true, false),
        AccountMeta::readonly(token_program.key()),
    ];
    invoke_as_launch::<6>(
        &l,
        &data,
        &metas,
        &[market, house_portfolio, launch_authority, escrow, vault_token, token_program],
    )?;

    let mut buf = launch
        .try_borrow_mut_data()
        .map_err(|_| PositionError::InvalidAccountData)?;
    add_swept_total(&mut buf, amount)?;
    Ok(())
}

// ---------- ReclaimHouse (creator, slot-gated, the only value exit) ----------

fn process_reclaim_house(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    amount: u128,
) -> ProgramResult {
    let [launch, launch_authority, creator, market, house_portfolio, vault_token, creator_token, token_program, hlp_config, house_lock, openperps_program, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    let l = load_launch(program_id, launch)?;
    require_authority(program_id, &l, launch_authority)?;
    require_creator(&l, creator)?;
    require_bindings(&l, market, openperps_program)?;

    // reclaim_slot == 0 means the seed is committed forever. Otherwise the
    // slot must have passed. Recorded once at InitLaunch, never mutable.
    if l.reclaim_slot == 0 || Clock::get()?.slot < l.reclaim_slot {
        return Err(PositionError::ReclaimLocked.into());
    }

    // The upstream handler enforces the rest: house solvency, open interest,
    // outstanding HLP shares, and its own house-lock timelock if one exists.
    let data = opcpi::encode_withdraw_house_vault(amount);
    let metas = [
        AccountMeta::new(market.key(), true, false),
        AccountMeta::new(house_portfolio.key(), true, false),
        AccountMeta::readonly_signer(launch_authority.key()),
        AccountMeta::new(vault_token.key(), true, false),
        AccountMeta::new(creator_token.key(), true, false),
        AccountMeta::readonly(token_program.key()),
        AccountMeta::readonly(hlp_config.key()),
        AccountMeta::readonly(house_lock.key()),
    ];
    invoke_as_launch::<8>(
        &l,
        &data,
        &metas,
        &[
            market,
            house_portfolio,
            launch_authority,
            vault_token,
            creator_token,
            token_program,
            hlp_config,
            house_lock,
        ],
    )
}

// ---------- Position positions ----------

/// Signer seeds for a position PDA `[POSITION_SEED, nft_mint, bump]`.
macro_rules! position_signer {
    ($mint_key:expr, $bump_arr:expr) => {
        Signer::from(
            [
                Seed::from(POSITION_SEED),
                Seed::from($mint_key.as_ref()),
                Seed::from($bump_arr.as_ref()),
            ]
            .as_ref(),
        )
    };
}

#[allow(clippy::too_many_arguments)]
fn process_open_position(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    side: u8,
    asset_index: u32,
    size_q: u128,
    exec_price: u64,
    fee_bps: u64,
    deposit_amount: u128,
    position_bump: u8,
    portfolio_bump: u8,
) -> ProgramResult {
    let [launch, market, house_portfolio, portfolio, position, nft_mint, holder, holder_nft, position_token, vault_token, token_program, token22_program, system_program, openperps_program, house_cap, fee_config, risk_config, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    if !holder.is_signer() {
        return Err(PositionError::MissingRequiredSignature.into());
    }
    // A position with no collateral or no exposure is meaningless; refuse
    // early rather than mint a dead NFT.
    if deposit_amount == 0 || size_q == 0 {
        return Err(PositionError::InvalidInstructionData.into());
    }
    // Two token programs are in play: v1 for the collateral (the launch mint)
    // and Token-2022 for the position NFT. Pin both identities.
    if *token_program.key() != opcpi::TOKEN_PROGRAM_ID
        || *token22_program.key() != opcpi::TOKEN_2022_PROGRAM_ID
    {
        return Err(PositionError::InvalidAccountData.into());
    }

    let l = load_launch(program_id, launch)?;
    require_bindings(&l, market, openperps_program)?;

    // The position owner is the `[POSITION_SEED, nft_mint]` PDA; the OpenPerps
    // portfolio must be the canonical `[PORTFOLIO_SEED, position, market]`
    // under the OpenPerps program.
    let derived_position = create_program_address(
        &[POSITION_SEED, nft_mint.key().as_ref(), &[position_bump]],
        program_id,
    )
    .map_err(|_| PositionError::InvalidAccountData)?;
    if *position.key() != derived_position {
        return Err(PositionError::InvalidAccountData.into());
    }
    let derived_portfolio = create_program_address(
        &[
            PORTFOLIO_SEED,
            position.key().as_ref(),
            market.key().as_ref(),
            &[portfolio_bump],
        ],
        &l.openperps_program,
    )
    .map_err(|_| PositionError::InvalidAccountData)?;
    if *portfolio.key() != derived_portfolio {
        return Err(PositionError::InvalidAccountData.into());
    }

    // The NFT mint must be a fresh Token-2022 mint fully surrendered to the
    // position PDA: supply 0, decimals 0, mint authority == position PDA, no
    // freeze authority, and EXACTLY the whitelisted extensions
    // (MintCloseAuthority == position PDA, MetadataPointer == the mint
    // itself). After this instruction the supply is fixed at exactly 1.
    if unsafe { nft_mint.owner() } != &opcpi::TOKEN_2022_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }
    {
        let m = nft_mint
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        verify_position_mint(&m, nft_mint.key(), position.key())?;
    }
    // The NFT lands in a Token-2022 account of that mint (usually the holder's).
    if unsafe { holder_nft.owner() } != &opcpi::TOKEN_2022_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }
    {
        let a = holder_nft
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        if token_account_mint(&a)? != *nft_mint.key() {
            return Err(PositionError::InvalidAccountData.into());
        }
    }
    // The collateral source must be owned by the position PDA (pre-funded by
    // the holder in the same transaction) and hold the launch mint, so the
    // upstream Deposit's SPL transfer is authorized by the PDA's signature.
    if unsafe { position_token.owner() } != &opcpi::TOKEN_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }
    {
        let a = position_token
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        if token_account_mint(&a)? != l.mint || token_account_owner(&a)? != *position.key() {
            return Err(PositionError::InvalidAccountData.into());
        }
    }

    let bump_arr = [position_bump];

    // 1) Write the metadata INTO the mint account (TokenMetadata extension:
    //    fully on-chain, no URI hosting), mint the single position unit to
    //    the holder, then destroy the mint authority: supply is 1, forever.
    let name: &str = if side == 1 {
        "OpenPerps Short Position"
    } else {
        "OpenPerps Long Position"
    };
    opcpi::token_metadata_initialize(
        nft_mint,
        position,
        position,
        name,
        "OPPOS",
        &[position_signer!(nft_mint.key(), bump_arr)],
    )?;
    opcpi::token_mint_to_one(
        &opcpi::TOKEN_2022_PROGRAM_ID,
        nft_mint,
        holder_nft,
        position,
        &[position_signer!(nft_mint.key(), bump_arr)],
    )?;
    opcpi::token_revoke_mint_authority(
        &opcpi::TOKEN_2022_PROGRAM_ID,
        nft_mint,
        position,
        &[position_signer!(nft_mint.key(), bump_arr)],
    )?;

    // 2) Create the PDA-owned portfolio (the PDA pays rent; the holder
    //    pre-funds it with lamports in the same transaction).
    {
        let data = opcpi::encode_init_portfolio(portfolio_bump);
        let metas = [
            AccountMeta::new(portfolio.key(), true, false),
            AccountMeta::readonly(market.key()),
            AccountMeta::new(position.key(), true, true),
            AccountMeta::readonly(system_program.key()),
        ];
        let ix = Instruction {
            program_id: &l.openperps_program,
            data: &data,
            accounts: &metas,
        };
        invoke_signed::<4>(
            &ix,
            &[portfolio, market, position, system_program],
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }

    // 3) Deposit the collateral from the PDA-owned token account.
    {
        let data = opcpi::encode_deposit(deposit_amount);
        let metas = [
            AccountMeta::new(market.key(), true, false),
            AccountMeta::new(portfolio.key(), true, false),
            AccountMeta::readonly_signer(position.key()),
            AccountMeta::new(position_token.key(), true, false),
            AccountMeta::new(vault_token.key(), true, false),
            AccountMeta::readonly(token_program.key()),
        ];
        let ix = Instruction {
            program_id: &l.openperps_program,
            data: &data,
            accounts: &metas,
        };
        invoke_signed::<6>(
            &ix,
            &[market, portfolio, position, position_token, vault_token, token_program],
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }

    // 4) Place the order. The upstream handler runs the whole risk stack
    //    (margin, OI caps, fee floor, dynamic spread) against the House.
    {
        let data = opcpi::encode_place_order(side, asset_index, size_q, exec_price, fee_bps);
        let metas = [
            AccountMeta::new(market.key(), true, false),
            AccountMeta::new(portfolio.key(), true, false),
            AccountMeta::new(house_portfolio.key(), true, false),
            AccountMeta::readonly_signer(position.key()),
            AccountMeta::readonly(house_cap.key()),
            AccountMeta::readonly(fee_config.key()),
            AccountMeta::readonly(risk_config.key()),
        ];
        let ix = Instruction {
            program_id: &l.openperps_program,
            data: &data,
            accounts: &metas,
        };
        invoke_signed::<7>(
            &ix,
            &[market, portfolio, house_portfolio, position, house_cap, fee_config, risk_config],
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn process_close_position(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    side: u8,
    asset_index: u32,
    size_q: u128,
    exec_price: u64,
    fee_bps: u64,
    withdraw_amount: u128,
    position_bump: u8,
) -> ProgramResult {
    let [launch, market, house_portfolio, portfolio, position, nft_mint, holder, holder_nft, position_token, vault_token, holder_token, token_program, token22_program, openperps_program, house_cap, fee_config, risk_config, ..] =
        accounts
    else {
        return Err(PositionError::InvalidInstruction.into());
    };
    if !holder.is_signer() {
        return Err(PositionError::MissingRequiredSignature.into());
    }
    if *token_program.key() != opcpi::TOKEN_PROGRAM_ID
        || *token22_program.key() != opcpi::TOKEN_2022_PROGRAM_ID
    {
        return Err(PositionError::InvalidAccountData.into());
    }

    let l = load_launch(program_id, launch)?;
    require_bindings(&l, market, openperps_program)?;

    let derived_position = create_program_address(
        &[POSITION_SEED, nft_mint.key().as_ref(), &[position_bump]],
        program_id,
    )
    .map_err(|_| PositionError::InvalidAccountData)?;
    if *position.key() != derived_position {
        return Err(PositionError::InvalidAccountData.into());
    }

    // Bearer check: the signer must hold exactly the 1-of-1 position NFT. This
    // is the ONLY authorization; there is no allowlist and no creator override.
    if unsafe { holder_nft.owner() } != &opcpi::TOKEN_2022_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }
    {
        let a = holder_nft
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        if token_account_mint(&a)? != *nft_mint.key()
            || token_account_owner(&a)? != *holder.key()
            || token_account_amount(&a)? != 1
        {
            return Err(PositionError::NotPositionHolder.into());
        }
    }
    // The canonical collateral staging account (closed below, rent to holder).
    if unsafe { position_token.owner() } != &opcpi::TOKEN_PROGRAM_ID {
        return Err(PositionError::InvalidAccountOwner.into());
    }
    {
        let a = position_token
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        if token_account_mint(&a)? != l.mint || token_account_owner(&a)? != *position.key() {
            return Err(PositionError::InvalidAccountData.into());
        }
    }

    let bump_arr = [position_bump];

    // 1) Flatten. Correctness is enforced by the ENGINE, not trusted from the
    //    caller: if these params do not fully close the position, the
    //    Withdraw below refuses (open legs) and the whole close reverts.
    //    size_q == 0 skips (already flat, e.g. fully liquidated).
    if size_q > 0 {
        let data = opcpi::encode_place_order(side, asset_index, size_q, exec_price, fee_bps);
        let metas = [
            AccountMeta::new(market.key(), true, false),
            AccountMeta::new(portfolio.key(), true, false),
            AccountMeta::new(house_portfolio.key(), true, false),
            AccountMeta::readonly_signer(position.key()),
            AccountMeta::readonly(house_cap.key()),
            AccountMeta::readonly(fee_config.key()),
            AccountMeta::readonly(risk_config.key()),
        ];
        let ix = Instruction {
            program_id: &l.openperps_program,
            data: &data,
            accounts: &metas,
        };
        invoke_signed::<7>(
            &ix,
            &[market, portfolio, house_portfolio, position, house_cap, fee_config, risk_config],
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }

    // 2) Realize the released PnL into withdrawable capital. Permissionless
    //    upstream; the holder's outer signature satisfies its signer slot.
    {
        let data = opcpi::encode_settle_pnl();
        let metas = [
            AccountMeta::new(market.key(), true, false),
            AccountMeta::new(portfolio.key(), true, false),
            AccountMeta::readonly_signer(holder.key()),
        ];
        let ix = Instruction {
            program_id: &l.openperps_program,
            data: &data,
            accounts: &metas,
        };
        invoke::<3>(&ix, &[market, portfolio, holder])?;
    }

    // 3) Pay out principal plus PnL straight to the holder's token account.
    if withdraw_amount > 0 {
        let data = opcpi::encode_withdraw(withdraw_amount);
        let metas = [
            AccountMeta::new(market.key(), true, false),
            AccountMeta::new(portfolio.key(), true, false),
            AccountMeta::readonly_signer(position.key()),
            AccountMeta::new(vault_token.key(), true, false),
            AccountMeta::new(holder_token.key(), true, false),
            AccountMeta::readonly(token_program.key()),
        ];
        let ix = Instruction {
            program_id: &l.openperps_program,
            data: &data,
            accounts: &metas,
        };
        invoke_signed::<6>(
            &ix,
            &[market, portfolio, position, vault_token, holder_token, token_program],
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }

    // 4) Burn the position NFT. The position PDA can never sign again
    //    because no one can ever hold the NFT again.
    opcpi::token_burn_one(&opcpi::TOKEN_2022_PROGRAM_ID, holder_nft, nft_mint, holder)?;

    // 5) Rent hygiene: every account this position ever created is closed and
    //    every lamport flows back to the holder.
    //    5a) Drain any dust from the staging account first (a stranger's
    //        donation must never wedge the close), then close it.
    let staged = {
        let a = position_token
            .try_borrow_data()
            .map_err(|_| PositionError::InvalidAccountData)?;
        token_account_amount(&a)?
    };
    if staged > 0 {
        opcpi::token_transfer_signed(
            &opcpi::TOKEN_PROGRAM_ID,
            position_token,
            holder_token,
            position,
            staged,
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }
    opcpi::token_close_account(
        &opcpi::TOKEN_PROGRAM_ID,
        position_token,
        holder,
        position,
        &[position_signer!(nft_mint.key(), bump_arr)],
    )?;
    //    5b) Close the holder's NFT token account (empty after the burn).
    opcpi::token_close_account(
        &opcpi::TOKEN_2022_PROGRAM_ID,
        holder_nft,
        holder,
        holder,
        &[],
    )?;
    //    5c) Close the mint itself (supply is 0 after the burn; the
    //        MintCloseAuthority verified at open is the position PDA).
    opcpi::token_close_account(
        &opcpi::TOKEN_2022_PROGRAM_ID,
        nft_mint,
        holder,
        position,
        &[position_signer!(nft_mint.key(), bump_arr)],
    )?;
    //    5d) Sweep the position PDA's leftover lamports (rent prefund surplus).
    let leftover = position.lamports();
    if leftover > 0 {
        opcpi::system_transfer_signed(
            position,
            holder,
            leftover,
            &[position_signer!(nft_mint.key(), bump_arr)],
        )?;
    }

    Ok(())
}
