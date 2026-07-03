/// High-level launch builder: every instruction, in order, to stand up a
/// position market whose authority is the launch PDA from block one. Pure (no
/// network); fetch the rent numbers with `fetchLaunchRents` first.

import { Keypair, PublicKey, SystemProgram, type TransactionInstruction, type Connection } from "@solana/web3.js";
import {
  VAULT_SEED,
  housePortfolioPda,
  oracleAuthorityPda,
  riskConfigPda,
  marketAccountSize,
  portfolioAccountSize,
  RISK_TIER_VOLATILE,
} from "@opp-oss/sdk";

import { launchPda, launchStatePda, escrowAta, ATA_PROGRAM_ID, TOKEN_PROGRAM_ID } from "./pda.js";
import {
  initLaunchIx,
  proxyInitMarketIx,
  proxyCreateVaultIx,
  proxyCreateHouseVaultIx,
  proxySetOracleAuthorityIx,
  proxySetRiskConfigIx,
  proxyActivateMarketIx,
} from "./instructions.js";

/// Rent lamports the launch sequence needs. `configPda` intentionally
/// over-approximates the small upstream config PDAs (oracle authority, risk
/// config) with a 256-byte budget; the surplus stays on the launch PDA and is
/// negligible next to robustness against upstream layout growth.
export interface LaunchRents {
  launchState: bigint;
  market: bigint;
  vault: bigint;
  housePortfolio: bigint;
  configPda: bigint;
}

export async function fetchLaunchRents(
  connection: Connection,
  assetSlotCapacity: number,
): Promise<LaunchRents> {
  const [launchState, market, vault, housePortfolio, configPda] = await Promise.all([
    connection.getMinimumBalanceForRentExemption(200),
    connection.getMinimumBalanceForRentExemption(marketAccountSize(assetSlotCapacity)),
    connection.getMinimumBalanceForRentExemption(165),
    connection.getMinimumBalanceForRentExemption(portfolioAccountSize(assetSlotCapacity)),
    connection.getMinimumBalanceForRentExemption(256),
  ]);
  return {
    launchState: BigInt(launchState),
    market: BigInt(market),
    vault: BigInt(vault),
    housePortfolio: BigInt(housePortfolio),
    configPda: BigInt(configPda),
  };
}

export interface PositionLaunchInput {
  positionProgram: PublicKey;
  openperpsProgram: PublicKey;
  /// The creator: pays rents, is recorded in the launch, may reclaim after
  /// `reclaimSlot` (0 = never). The creator is NOT the market authority; the
  /// launch PDA is.
  creator: PublicKey;
  /// Fresh keypair public key for the market account (caller signs with it).
  market: PublicKey;
  /// The token that is base, quote, collateral, and House liquidity at once
  /// (coin-margin, enforced by the program template).
  mint: PublicKey;
  /// 32 bytes identifying the market group (random is fine).
  marketGroupId: Uint8Array;
  assetSlotCapacity: number;
  /// MANUAL mark seed price (6-decimal USD atoms).
  launchPriceAtoms: bigint;
  /// The relayer key that keeps the MANUAL mark alive until graduation.
  oracleAuthority: PublicKey;
  /// Slot after which the creator may reclaim the House seed. 0 = committed
  /// forever. Immutable once launched.
  reclaimSlot: bigint;
  rents: LaunchRents;
  /// Coin-margin risk profile; sensible defaults applied when omitted.
  risk?: {
    oiMultiplierBps?: bigint;
    maxBasePositionPerWallet?: bigint;
    maxStalenessPauseSlots?: bigint;
    impactKBps?: bigint;
    skewKBps?: bigint;
    maxSpreadBps?: bigint;
  };
}

export interface PositionLaunch {
  /// The launch STATE record.
  launch: PublicKey;
  /// The launch AUTHORITY (market authority + escrow owner). Point the lock
  /// platform's stream recipient at this address.
  launchAuthority: PublicKey;
  escrow: PublicKey;
  vault: PublicKey;
  housePortfolio: PublicKey;
  /// Ordered. First chunk must be signed by the market keypair as well.
  instructions: TransactionInstruction[];
}

/// The associated-token-account create instruction (idempotent), hand-built so
/// the SDK has no dependency beyond web3.js.
export function createAtaIdempotentIx(args: {
  payer: PublicKey;
  ataAddress: PublicKey;
  owner: PublicKey;
  mint: PublicKey;
  /// v1 by default; pass TOKEN_2022_PROGRAM_ID for a position-NFT account.
  tokenProgram?: PublicKey;
}): TransactionInstruction {
  return {
    programId: ATA_PROGRAM_ID,
    keys: [
      { pubkey: args.payer, isSigner: true, isWritable: true },
      { pubkey: args.ataAddress, isSigner: false, isWritable: true },
      { pubkey: args.owner, isSigner: false, isWritable: false },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: args.tokenProgram ?? TOKEN_PROGRAM_ID, isSigner: false, isWritable: false },
    ],
    data: Buffer.from([1]),
  } as TransactionInstruction;
}

export function buildPositionLaunch(input: PositionLaunchInput): PositionLaunch {
  const [launchAuthority, authorityBump] = launchPda(input.positionProgram, input.market);
  const [launch, stateBump] = launchStatePda(input.positionProgram, input.market);
  const [escrow, escrowBump] = escrowAta(launchAuthority, input.mint);
  const [vault, vaultBump] = PublicKey.findProgramAddressSync(
    [VAULT_SEED, input.market.toBuffer()],
    input.openperpsProgram,
  );
  const [housePortfolio, houseBump] = housePortfolioPda(input.openperpsProgram, input.market);
  const [oraclePda, oracleBump] = oracleAuthorityPda(input.openperpsProgram, input.market);
  const [riskPda, riskBump] = riskConfigPda(input.openperpsProgram, input.market);

  const common = {
    positionProgram: input.positionProgram,
    launch,
    launchAuthority,
    creator: input.creator,
    market: input.market,
    openperpsProgram: input.openperpsProgram,
  };

  const risk = input.risk ?? {};
  const instructions: TransactionInstruction[] = [
    // 0) The market account itself (signed by the market keypair).
    SystemProgram.createAccount({
      fromPubkey: input.creator,
      newAccountPubkey: input.market,
      lamports: Number(input.rents.market),
      space: marketAccountSize(input.assetSlotCapacity),
      programId: input.openperpsProgram,
    }),
    // 1) The escrow ATA, so the lock platform has a target from minute zero.
    createAtaIdempotentIx({
      payer: input.creator,
      ataAddress: escrow,
      owner: launchAuthority,
      mint: input.mint,
    }),
    // 2) The launch record (binds program, market, mint, escrow, creator,
    //    reclaim policy; all immutable).
    initLaunchIx({
      ...common,
      mint: input.mint,
      escrow,
      reclaimSlot: input.reclaimSlot,
      stateBump,
      authorityBump,
      escrowBump,
    }),
    // 3) The market, owned by the launch PDA. Coin-margin + MANUAL oracle are
    //    enforced by the on-chain template, not by this builder.
    proxyInitMarketIx({
      ...common,
      mint: input.mint,
      marketGroupId: input.marketGroupId,
      assetSlotCapacity: input.assetSlotCapacity,
      vaultBump,
      riskTier: RISK_TIER_VOLATILE,
    }),
    // 4) Vault + House (the launch PDA pays; the creator tops it up in-ix).
    proxyCreateVaultIx({
      ...common,
      vault,
      mint: input.mint,
      fundLamports: input.rents.vault,
    }),
    proxyCreateHouseVaultIx({
      ...common,
      housePortfolio,
      houseBump,
      fundLamports: input.rents.housePortfolio,
    }),
    // 5) The MANUAL-mark relayer key (visible on-chain; the trust report
    //    surfaces it until the oracle graduates).
    proxySetOracleAuthorityIx({
      ...common,
      oracleAuthorityPda: oraclePda,
      newAuthority: input.oracleAuthority,
      bump: oracleBump,
      fundLamports: input.rents.configPda,
    }),
    // 6) The coin-margin risk profile.
    proxySetRiskConfigIx({
      ...common,
      riskConfigPda: riskPda,
      oiMultiplierBps: risk.oiMultiplierBps ?? 50_000n, // House OI cap: 5x equity
      maxBasePositionPerWallet: risk.maxBasePositionPerWallet ?? 0n,
      maxStalenessPauseSlots: risk.maxStalenessPauseSlots ?? 300n,
      impactKBps: risk.impactKBps ?? 100n,
      skewKBps: risk.skewKBps ?? 100n,
      maxSpreadBps: risk.maxSpreadBps ?? 200n,
      bump: riskBump,
      fundLamports: input.rents.configPda,
    }),
    // 7) Go live at the launch price.
    proxyActivateMarketIx({
      ...common,
      assetIndex: 0,
      price: input.launchPriceAtoms,
    }),
  ];

  return { launch, launchAuthority, escrow, vault, housePortfolio, instructions };
}

/// Convenience: a fresh 32-byte market group id.
export function randomMarketGroupId(): Uint8Array {
  return Keypair.generate().publicKey.toBytes();
}
