/// Instruction builders for the Position program. Byte layouts and account
/// orders mirror `program/src/instruction.rs` exactly; the Rust unit tests pin
/// the same layouts against the upstream OpenPerps decoder.

import { PublicKey, SystemProgram, TransactionInstruction } from "@solana/web3.js";

import { TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID } from "./pda.js";

export enum Tag {
  InitLaunch = 0,
  ProxyInitMarket = 1,
  ProxyCreateVault = 2,
  ProxyCreateHouseVault = 3,
  ProxySetOracleAuthority = 4,
  ProxyActivateMarket = 5,
  ProxySetRiskConfig = 6,
  ProxySetDexPool = 7,
  SweepToHouse = 8,
  ReclaimHouse = 9,
  OpenPosition = 10,
  ClosePosition = 11,
}

function writeU32LE(buf: Uint8Array, offset: number, value: number): void {
  new DataView(buf.buffer, buf.byteOffset).setUint32(offset, value, true);
}

function writeU64LE(buf: Uint8Array, offset: number, value: bigint): void {
  new DataView(buf.buffer, buf.byteOffset).setBigUint64(offset, value, true);
}

function writeU128LE(buf: Uint8Array, offset: number, value: bigint): void {
  const dv = new DataView(buf.buffer, buf.byteOffset);
  dv.setBigUint64(offset, value & 0xffffffffffffffffn, true);
  dv.setBigUint64(offset + 8, value >> 64n, true);
}

// ---------- encoders ----------

export function encodeInitLaunch(
  market: Uint8Array,
  reclaimSlot: bigint,
  stateBump: number,
  authorityBump: number,
  escrowBump: number,
): Buffer {
  const d = new Uint8Array(1 + 32 + 8 + 1 + 1 + 1);
  d[0] = Tag.InitLaunch;
  d.set(market, 1);
  writeU64LE(d, 33, reclaimSlot);
  d[41] = stateBump;
  d[42] = authorityBump;
  d[43] = escrowBump;
  return Buffer.from(d);
}

export function encodeProxyInitMarket(
  marketGroupId: Uint8Array,
  assetSlotCapacity: number,
  vaultBump: number,
  riskTier: number,
): Buffer {
  const d = new Uint8Array(1 + 32 + 4 + 1 + 1);
  d[0] = Tag.ProxyInitMarket;
  d.set(marketGroupId, 1);
  writeU32LE(d, 33, assetSlotCapacity);
  d[37] = vaultBump;
  d[38] = riskTier;
  return Buffer.from(d);
}

export function encodeProxyCreateVault(fundLamports: bigint): Buffer {
  const d = new Uint8Array(1 + 8);
  d[0] = Tag.ProxyCreateVault;
  writeU64LE(d, 1, fundLamports);
  return Buffer.from(d);
}

export function encodeProxyCreateHouseVault(houseBump: number, fundLamports: bigint): Buffer {
  const d = new Uint8Array(1 + 1 + 8);
  d[0] = Tag.ProxyCreateHouseVault;
  d[1] = houseBump;
  writeU64LE(d, 2, fundLamports);
  return Buffer.from(d);
}

export function encodeProxySetOracleAuthority(
  newAuthority: Uint8Array,
  bump: number,
  fundLamports: bigint,
): Buffer {
  const d = new Uint8Array(1 + 32 + 1 + 8);
  d[0] = Tag.ProxySetOracleAuthority;
  d.set(newAuthority, 1);
  d[33] = bump;
  writeU64LE(d, 34, fundLamports);
  return Buffer.from(d);
}

export function encodeProxyActivateMarket(assetIndex: number, price: bigint): Buffer {
  const d = new Uint8Array(1 + 4 + 8);
  d[0] = Tag.ProxyActivateMarket;
  writeU32LE(d, 1, assetIndex);
  writeU64LE(d, 5, price);
  return Buffer.from(d);
}

export function encodeProxySetRiskConfig(args: {
  oiMultiplierBps: bigint;
  maxBasePositionPerWallet: bigint;
  maxStalenessPauseSlots: bigint;
  impactKBps: bigint;
  skewKBps: bigint;
  maxSpreadBps: bigint;
  bump: number;
  fundLamports: bigint;
}): Buffer {
  const d = new Uint8Array(1 + 8 + 16 + 8 + 8 + 8 + 8 + 1 + 8);
  d[0] = Tag.ProxySetRiskConfig;
  writeU64LE(d, 1, args.oiMultiplierBps);
  writeU128LE(d, 9, args.maxBasePositionPerWallet);
  writeU64LE(d, 25, args.maxStalenessPauseSlots);
  writeU64LE(d, 33, args.impactKBps);
  writeU64LE(d, 41, args.skewKBps);
  writeU64LE(d, 49, args.maxSpreadBps);
  d[57] = args.bump;
  writeU64LE(d, 58, args.fundLamports);
  return Buffer.from(d);
}

export function encodeProxySetDexPool(args: {
  baseVault: Uint8Array;
  quoteVault: Uint8Array;
  baseDecimals: number;
  minQuoteDepth: bigint;
  bump: number;
  fundLamports: bigint;
}): Buffer {
  const d = new Uint8Array(1 + 32 + 32 + 1 + 8 + 1 + 8);
  d[0] = Tag.ProxySetDexPool;
  d.set(args.baseVault, 1);
  d.set(args.quoteVault, 33);
  d[65] = args.baseDecimals;
  writeU64LE(d, 66, args.minQuoteDepth);
  d[74] = args.bump;
  writeU64LE(d, 75, args.fundLamports);
  return Buffer.from(d);
}

export function encodeSweepToHouse(): Buffer {
  return Buffer.from([Tag.SweepToHouse]);
}

export function encodeReclaimHouse(amount: bigint): Buffer {
  const d = new Uint8Array(1 + 16);
  d[0] = Tag.ReclaimHouse;
  writeU128LE(d, 1, amount);
  return Buffer.from(d);
}

export function encodeOpenPosition(args: {
  side: number;
  assetIndex: number;
  sizeQ: bigint;
  execPrice: bigint;
  feeBps: bigint;
  depositAmount: bigint;
  positionBump: number;
  portfolioBump: number;
}): Buffer {
  const d = new Uint8Array(1 + 1 + 4 + 16 + 8 + 8 + 16 + 1 + 1);
  d[0] = Tag.OpenPosition;
  d[1] = args.side;
  writeU32LE(d, 2, args.assetIndex);
  writeU128LE(d, 6, args.sizeQ);
  writeU64LE(d, 22, args.execPrice);
  writeU64LE(d, 30, args.feeBps);
  writeU128LE(d, 38, args.depositAmount);
  d[54] = args.positionBump;
  d[55] = args.portfolioBump;
  return Buffer.from(d);
}

export function encodeClosePosition(args: {
  side: number;
  assetIndex: number;
  sizeQ: bigint;
  execPrice: bigint;
  feeBps: bigint;
  withdrawAmount: bigint;
  positionBump: number;
}): Buffer {
  const d = new Uint8Array(1 + 1 + 4 + 16 + 8 + 8 + 16 + 1);
  d[0] = Tag.ClosePosition;
  d[1] = args.side;
  writeU32LE(d, 2, args.assetIndex);
  writeU128LE(d, 6, args.sizeQ);
  writeU64LE(d, 22, args.execPrice);
  writeU64LE(d, 30, args.feeBps);
  writeU128LE(d, 38, args.withdrawAmount);
  d[54] = args.positionBump;
  return Buffer.from(d);
}

// ---------- TransactionInstruction builders ----------

export function initLaunchIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  mint: PublicKey;
  escrow: PublicKey;
  openperpsProgram: PublicKey;
  market: PublicKey;
  reclaimSlot: bigint;
  stateBump: number;
  authorityBump: number;
  escrowBump: number;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: true },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: false },
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: args.escrow, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
    data: encodeInitLaunch(
      args.market.toBytes(),
      args.reclaimSlot,
      args.stateBump,
      args.authorityBump,
      args.escrowBump,
    ),
  });
}

export function proxyInitMarketIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  market: PublicKey;
  mint: PublicKey;
  openperpsProgram: PublicKey;
  marketGroupId: Uint8Array;
  assetSlotCapacity: number;
  vaultBump: number;
  riskTier: number;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: false },
      { pubkey: args.creator, isSigner: true, isWritable: false },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxyInitMarket(
      args.marketGroupId,
      args.assetSlotCapacity,
      args.vaultBump,
      args.riskTier,
    ),
  });
}

export function proxyCreateVaultIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  market: PublicKey;
  vault: PublicKey;
  mint: PublicKey;
  openperpsProgram: PublicKey;
  fundLamports: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: true },
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: args.market, isSigner: false, isWritable: false },
      { pubkey: args.vault, isSigner: false, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: TOKEN_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxyCreateVault(args.fundLamports),
  });
}

export function proxyCreateHouseVaultIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  market: PublicKey;
  housePortfolio: PublicKey;
  openperpsProgram: PublicKey;
  houseBump: number;
  fundLamports: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: true },
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.housePortfolio, isSigner: false, isWritable: true },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxyCreateHouseVault(args.houseBump, args.fundLamports),
  });
}

export function proxySetOracleAuthorityIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  oracleAuthorityPda: PublicKey;
  market: PublicKey;
  openperpsProgram: PublicKey;
  newAuthority: PublicKey;
  bump: number;
  fundLamports: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: true },
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: args.oracleAuthorityPda, isSigner: false, isWritable: true },
      { pubkey: args.market, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxySetOracleAuthority(args.newAuthority.toBytes(), args.bump, args.fundLamports),
  });
}

export function proxyActivateMarketIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  market: PublicKey;
  openperpsProgram: PublicKey;
  assetIndex: number;
  price: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: false },
      { pubkey: args.creator, isSigner: true, isWritable: false },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxyActivateMarket(args.assetIndex, args.price),
  });
}

export function proxySetRiskConfigIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  riskConfigPda: PublicKey;
  market: PublicKey;
  openperpsProgram: PublicKey;
  oiMultiplierBps: bigint;
  maxBasePositionPerWallet: bigint;
  maxStalenessPauseSlots: bigint;
  impactKBps: bigint;
  skewKBps: bigint;
  maxSpreadBps: bigint;
  bump: number;
  fundLamports: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: true },
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: args.riskConfigPda, isSigner: false, isWritable: true },
      { pubkey: args.market, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxySetRiskConfig(args),
  });
}

export function proxySetDexPoolIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  dexPoolPda: PublicKey;
  market: PublicKey;
  openperpsProgram: PublicKey;
  baseVault: PublicKey;
  quoteVault: PublicKey;
  baseDecimals: number;
  minQuoteDepth: bigint;
  bump: number;
  fundLamports: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: true },
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: args.dexPoolPda, isSigner: false, isWritable: true },
      { pubkey: args.market, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeProxySetDexPool({
      baseVault: args.baseVault.toBytes(),
      quoteVault: args.quoteVault.toBytes(),
      baseDecimals: args.baseDecimals,
      minQuoteDepth: args.minQuoteDepth,
      bump: args.bump,
      fundLamports: args.fundLamports,
    }),
  });
}

/// PERMISSIONLESS: push everything the lock platform has streamed into the
/// escrow onward into the House. Any signer can crank it.
export function sweepToHouseIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  escrow: PublicKey;
  market: PublicKey;
  housePortfolio: PublicKey;
  vaultToken: PublicKey;
  openperpsProgram: PublicKey;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: true },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: false },
      { pubkey: args.escrow, isSigner: false, isWritable: true },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.housePortfolio, isSigner: false, isWritable: true },
      { pubkey: args.vaultToken, isSigner: false, isWritable: true },
      { pubkey: TOKEN_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeSweepToHouse(),
  });
}

export function reclaimHouseIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  launchAuthority: PublicKey;
  creator: PublicKey;
  market: PublicKey;
  housePortfolio: PublicKey;
  vaultToken: PublicKey;
  creatorToken: PublicKey;
  hlpConfig: PublicKey;
  houseLock: PublicKey;
  openperpsProgram: PublicKey;
  amount: bigint;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.launchAuthority, isSigner: false, isWritable: false },
      { pubkey: args.creator, isSigner: true, isWritable: false },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.housePortfolio, isSigner: false, isWritable: true },
      { pubkey: args.vaultToken, isSigner: false, isWritable: true },
      { pubkey: args.creatorToken, isSigner: false, isWritable: true },
      { pubkey: TOKEN_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: args.hlpConfig, isSigner: false, isWritable: false },
      { pubkey: args.houseLock, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
    ],
    data: encodeReclaimHouse(args.amount),
  });
}

export function openPositionIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  market: PublicKey;
  housePortfolio: PublicKey;
  portfolio: PublicKey;
  position: PublicKey;
  nftMint: PublicKey;
  holder: PublicKey;
  holderNftAccount: PublicKey;
  positionToken: PublicKey;
  vaultToken: PublicKey;
  openperpsProgram: PublicKey;
  houseCap: PublicKey;
  feeConfig: PublicKey;
  riskConfig: PublicKey;
  side: number;
  assetIndex: number;
  sizeQ: bigint;
  execPrice: bigint;
  feeBps: bigint;
  depositAmount: bigint;
  positionBump: number;
  portfolioBump: number;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.housePortfolio, isSigner: false, isWritable: true },
      { pubkey: args.portfolio, isSigner: false, isWritable: true },
      { pubkey: args.position, isSigner: false, isWritable: true },
      { pubkey: args.nftMint, isSigner: false, isWritable: true },
      { pubkey: args.holder, isSigner: true, isWritable: true },
      { pubkey: args.holderNftAccount, isSigner: false, isWritable: true },
      { pubkey: args.positionToken, isSigner: false, isWritable: true },
      { pubkey: args.vaultToken, isSigner: false, isWritable: true },
      { pubkey: TOKEN_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: TOKEN_2022_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
      { pubkey: args.houseCap, isSigner: false, isWritable: false },
      { pubkey: args.feeConfig, isSigner: false, isWritable: false },
      { pubkey: args.riskConfig, isSigner: false, isWritable: false },
    ],
    data: encodeOpenPosition(args),
  });
}

export function closePositionIx(args: {
  positionProgram: PublicKey;
  launch: PublicKey;
  market: PublicKey;
  housePortfolio: PublicKey;
  portfolio: PublicKey;
  position: PublicKey;
  nftMint: PublicKey;
  holder: PublicKey;
  holderNftAccount: PublicKey;
  positionToken: PublicKey;
  vaultToken: PublicKey;
  holderToken: PublicKey;
  openperpsProgram: PublicKey;
  houseCap: PublicKey;
  feeConfig: PublicKey;
  riskConfig: PublicKey;
  side: number;
  assetIndex: number;
  sizeQ: bigint;
  execPrice: bigint;
  feeBps: bigint;
  withdrawAmount: bigint;
  positionBump: number;
}): TransactionInstruction {
  return new TransactionInstruction({
    programId: args.positionProgram,
    keys: [
      { pubkey: args.launch, isSigner: false, isWritable: false },
      { pubkey: args.market, isSigner: false, isWritable: true },
      { pubkey: args.housePortfolio, isSigner: false, isWritable: true },
      { pubkey: args.portfolio, isSigner: false, isWritable: true },
      { pubkey: args.position, isSigner: false, isWritable: true },
      { pubkey: args.nftMint, isSigner: false, isWritable: true },
      { pubkey: args.holder, isSigner: true, isWritable: true },
      { pubkey: args.holderNftAccount, isSigner: false, isWritable: true },
      { pubkey: args.positionToken, isSigner: false, isWritable: true },
      { pubkey: args.vaultToken, isSigner: false, isWritable: true },
      { pubkey: args.holderToken, isSigner: false, isWritable: true },
      { pubkey: TOKEN_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: TOKEN_2022_PROGRAM_ID, isSigner: false, isWritable: false },
      { pubkey: args.openperpsProgram, isSigner: false, isWritable: false },
      { pubkey: args.houseCap, isSigner: false, isWritable: false },
      { pubkey: args.feeConfig, isSigner: false, isWritable: false },
      { pubkey: args.riskConfig, isSigner: false, isWritable: false },
    ],
    data: encodeClosePosition(args),
  });
}
