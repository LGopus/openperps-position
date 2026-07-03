/// End-to-end devnet run of the WHOLE story against real programs: a launch
/// whose authority is a PDA from genesis, liquidity that enters only via the
/// escrow sweep, a bearer position NFT with metadata inside the mint, and a
/// burn-to-close that pays out and returns every account's rent.
///
///   POSITION_PROGRAM_ID=<deployed id> \
///   OPENPERPS_PAYER=C:/tmp/op-devnet/id.json \
///   npx tsx scripts/devnet-e2e.ts
///
/// OPENPERPS_PROGRAM_ID defaults to the OpenPerps devnet reference deployment.

import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { resolve } from "node:path";
import {
  ComputeBudgetProgram,
  Connection,
  Keypair,
  PublicKey,
  Transaction,
  sendAndConfirmTransaction,
  type TransactionInstruction,
} from "@solana/web3.js";
import {
  createMint,
  createAssociatedTokenAccount,
  getAssociatedTokenAddressSync,
  mintTo,
  transfer,
  getAccount,
} from "@solana/spl-token";
import { DEVNET_PROGRAM_ID, decodePortfolioSummary } from "@opp-oss/sdk";

import {
  buildPositionLaunch,
  fetchLaunchRents,
  randomMarketGroupId,
  sweepToHouseIx,
  reclaimHouseIx,
  buildOpenPosition,
  buildClosePosition,
  fetchOpenRents,
  auditDeployment,
  launchPda,
  launchStatePda,
  SIDE_LONG,
  SIDE_SHORT,
} from "../src/index.js";

const RPC = process.env.OPENPERPS_RPC ?? "https://api.devnet.solana.com";
const PAYER_PATH = process.env.OPENPERPS_PAYER ?? resolve(homedir(), ".config/solana/id.json");
const POSITION_PROGRAM = new PublicKey(requireEnv("POSITION_PROGRAM_ID"));
const OPENPERPS_PROGRAM = new PublicKey(process.env.OPENPERPS_PROGRAM_ID ?? DEVNET_PROGRAM_ID);

const DECIMALS = 6;
const UNIT = 10n ** BigInt(DECIMALS);
const SUPPLY = 1_000_000n * UNIT;
const STREAMED = 200n * UNIT; // "vested" into the escrow (simulated stream)
const DEPOSIT = 100n * UNIT; // position collateral
const SIZE_Q = 100n * UNIT; // 1x exposure at the $1 mark
const PRICE = 1_000_000n; // $1 in 6dp atoms
const FEE_BPS = 5n;

function requireEnv(k: string): string {
  const v = process.env[k];
  if (!v) throw new Error(`missing env ${k}`);
  return v;
}

let passes = 0;
function check(cond: boolean, label: string): void {
  if (!cond) throw new Error(`ASSERT FAILED: ${label}`);
  passes++;
  console.log(`  PASS  ${label}`);
}
function section(t: string): void {
  console.log(`\n=== ${t} ===`);
}
function loadKeypair(path: string): Keypair {
  return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(path, "utf8")) as number[]));
}

async function send(
  conn: Connection,
  ixs: TransactionInstruction[],
  signers: Keypair[],
  label: string,
  cu = 400_000,
): Promise<string> {
  const tx = new Transaction().add(ComputeBudgetProgram.setComputeUnitLimit({ units: cu }), ...ixs);
  const sig = await sendAndConfirmTransaction(conn, tx, signers, { commitment: "confirmed" });
  console.log(`  ${label}  tx=${sig}`);
  return sig;
}

async function expectFail(fn: () => Promise<unknown>, label: string): Promise<void> {
  try {
    await fn();
  } catch {
    passes++;
    console.log(`  PASS  ${label} (reverted as expected)`);
    return;
  }
  throw new Error(`ASSERT FAILED: ${label} (expected revert)`);
}

async function main(): Promise<void> {
  const payer = loadKeypair(PAYER_PATH);
  const conn = new Connection(RPC, "confirmed");
  console.log(`rpc=${RPC}`);
  console.log(`position program=${POSITION_PROGRAM.toBase58()}`);
  console.log(`openperps program=${OPENPERPS_PROGRAM.toBase58()}`);
  console.log(`payer=${payer.publicKey.toBase58()} (${((await conn.getBalance(payer.publicKey)) / 1e9).toFixed(3)} SOL)`);

  section("0. programs executable");
  const [pb, op] = await Promise.all([
    conn.getAccountInfo(POSITION_PROGRAM),
    conn.getAccountInfo(OPENPERPS_PROGRAM),
  ]);
  check(!!pb?.executable && !!op?.executable, "both programs deployed and executable");

  section("1. launch token (v1 collateral mint)");
  const mint = await createMint(conn, payer, payer.publicKey, null, DECIMALS);
  const payerToken = await createAssociatedTokenAccount(conn, payer, mint, payer.publicKey);
  await mintTo(conn, payer, mint, payerToken, payer, SUPPLY);
  console.log(`  mint=${mint.toBase58()}`);

  section("2. launch: market authority is a PDA from genesis");
  const market = Keypair.generate();
  const rents = await fetchLaunchRents(conn, 1);
  const launch = buildPositionLaunch({
    positionProgram: POSITION_PROGRAM,
    openperpsProgram: OPENPERPS_PROGRAM,
    creator: payer.publicKey,
    market: market.publicKey,
    mint,
    marketGroupId: randomMarketGroupId(),
    assetSlotCapacity: 1,
    launchPriceAtoms: PRICE,
    oracleAuthority: payer.publicKey,
    reclaimSlot: 0n, // the seed is committed FOREVER
    rents,
    // Deterministic fees for the assertion math: spread off for this run.
    risk: {
      oiMultiplierBps: 50_000n,
      maxBasePositionPerWallet: 0n,
      maxStalenessPauseSlots: 1_000n,
      impactKBps: 0n,
      skewKBps: 0n,
      maxSpreadBps: 0n,
    },
  });
  const ix = launch.instructions;
  await send(conn, ix.slice(0, 3), [payer, market], "market account + escrow ATA + InitLaunch");
  await send(conn, ix.slice(3, 6), [payer], "ProxyInitMarket + ProxyCreateVault + ProxyCreateHouseVault");
  await send(conn, ix.slice(6, 9), [payer], "ProxySetOracleAuthority + ProxySetRiskConfig + ProxyActivateMarket");
  console.log(`  market=${market.publicKey.toBase58()}`);
  console.log(`  launch=${launch.launch.toBase58()}`);
  console.log(`  escrow=${launch.escrow.toBase58()}`);

  section("3. liquidity streams in: escrow -> permissionless sweep -> market");
  await transfer(conn, payer, payerToken, launch.escrow, payer, STREAMED);
  await send(
    conn,
    [
      sweepToHouseIx({
        positionProgram: POSITION_PROGRAM,
        launch: launch.launch,
        launchAuthority: launch.launchAuthority,
        escrow: launch.escrow,
        market: market.publicKey,
        housePortfolio: launch.housePortfolio,
        vaultToken: launch.vault,
        openperpsProgram: OPENPERPS_PROGRAM,
      }),
    ],
    [payer],
    "SweepToHouse",
  );
  const vaultBal = (await getAccount(conn, launch.vault)).amount;
  check(vaultBal === STREAMED, `vault holds the full streamed amount (${STREAMED})`);
  const houseAcc = await conn.getAccountInfo(launch.housePortfolio);
  check(
    decodePortfolioSummary(houseAcc!.data).capital === STREAMED,
    "liquidity capital equals the streamed amount (ledger and tokens moved atomically)",
  );

  section("4. the deployer cannot reclaim (committed forever)");
  const [hlp] = PublicKey.findProgramAddressSync(
    [new TextEncoder().encode("hlp"), market.publicKey.toBuffer()],
    OPENPERPS_PROGRAM,
  );
  const [houseLock] = PublicKey.findProgramAddressSync(
    [new TextEncoder().encode("houselck"), market.publicKey.toBuffer()],
    OPENPERPS_PROGRAM,
  );
  await expectFail(
    () =>
      send(
        conn,
        [
          reclaimHouseIx({
            positionProgram: POSITION_PROGRAM,
            launch: launch.launch,
            launchAuthority: launch.launchAuthority,
            creator: payer.publicKey,
            market: market.publicKey,
            housePortfolio: launch.housePortfolio,
            vaultToken: launch.vault,
            creatorToken: payerToken,
            hlpConfig: hlp,
            houseLock,
            openperpsProgram: OPENPERPS_PROGRAM,
            amount: 1n,
          }),
        ],
        [payer],
        "ReclaimHouse",
      ),
    "ReclaimHouse refused: reclaim_slot = 0 means never",
  );

  section("5. open a bearer position NFT (metadata inside the mint)");
  const nft = Keypair.generate();
  const open = buildOpenPosition({
    positionProgram: POSITION_PROGRAM,
    openperpsProgram: OPENPERPS_PROGRAM,
    launch: launch.launch,
    market: market.publicKey,
    mint,
    nftMint: nft.publicKey,
    holder: payer.publicKey,
    holderToken: payerToken,
    side: SIDE_LONG,
    assetIndex: 0,
    sizeQ: SIZE_Q,
    execPrice: PRICE,
    feeBps: FEE_BPS,
    depositAmount: DEPOSIT,
    rents: await fetchOpenRents(conn),
  });
  await send(conn, open.instructions, [payer, nft], "OpenPosition (mint NFT + portfolio + deposit + order)", 900_000);
  console.log(`  nft mint=${nft.publicKey.toBase58()}`);

  const nftAcc = await getAccount(conn, open.holderNftAccount, "confirmed", new PublicKey("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"));
  check(nftAcc.amount === 1n, "holder wallet holds exactly 1 position NFT");
  const mintInfo = await conn.getAccountInfo(nft.publicKey);
  const mintText = Buffer.from(mintInfo!.data).toString("latin1");
  check(mintText.includes("OpenPerps Long Position"), "metadata lives INSIDE the mint account (fully on-chain)");
  const pf = await conn.getAccountInfo(open.portfolio);
  const summary = decodePortfolioSummary(pf!.data);
  check(summary.capital > 0n && summary.capital <= DEPOSIT, `position capital on-chain (${summary.capital})`);
  check(summary.positions.length === 1 && summary.positions[0]!.sizeQ === SIZE_Q, "open leg recorded at the requested size");

  section("6. burn-to-close: payout + every lamport of rent back");
  const capital = summary.capital;
  const closeFee = (SIZE_Q * PRICE * FEE_BPS) / (10_000n * 1_000_000n);
  const withdraw = capital - closeFee;
  const balBefore = (await getAccount(conn, payerToken)).amount;
  const solBefore = await conn.getBalance(payer.publicKey);
  await send(
    conn,
    buildClosePosition({
      positionProgram: POSITION_PROGRAM,
      openperpsProgram: OPENPERPS_PROGRAM,
      launch: launch.launch,
      market: market.publicKey,
      mint,
      nftMint: nft.publicKey,
      holder: payer.publicKey,
      holderToken: payerToken,
      side: SIDE_SHORT,
      assetIndex: 0,
      sizeQ: SIZE_Q,
      execPrice: PRICE,
      feeBps: FEE_BPS,
      withdrawAmount: withdraw,
    }),
    [payer],
    "ClosePosition (flatten + settle + withdraw + burn + close accounts)",
    900_000,
  );
  const balAfter = (await getAccount(conn, payerToken)).amount;
  check(balAfter - balBefore === withdraw, `holder received principal minus fees (${withdraw})`);
  check((await conn.getAccountInfo(nft.publicKey)) === null, "NFT mint account CLOSED (rent reclaimed)");
  check((await conn.getAccountInfo(open.holderNftAccount)) === null, "holder NFT token account CLOSED");
  check((await conn.getAccountInfo(open.positionToken)) === null, "collateral staging account CLOSED");
  check((await conn.getBalance(open.position)) === 0, "position PDA swept to zero lamports");
  const solAfter = await conn.getBalance(payer.publicKey);
  console.log(`  net SOL cost of the whole open+close: ${((solBefore - solAfter) / 1e9).toFixed(6)} SOL (fees + stranded portfolio rent)`);

  section("7. trust report (what any stranger can verify)");
  const report = await auditDeployment({
    connection: conn,
    positionProgram: POSITION_PROGRAM,
    openperpsProgram: OPENPERPS_PROGRAM,
    market: market.publicKey,
  });
  for (const [k, c] of Object.entries(report.checks)) {
    console.log(`  ${c.ok ? "ok " : "!! "} ${k}: ${c.detail}`);
  }
  check(report.checks.launchRecord!.ok, "trust report: launch record binds program + market + escrow");
  check(report.checks.seedCommitted!.ok, "trust report: liquidity committed forever");
  const [expectedAuthority] = launchPda(POSITION_PROGRAM, market.publicKey);
  const [expectedState] = launchStatePda(POSITION_PROGRAM, market.publicKey);
  check(
    expectedAuthority.equals(launch.launchAuthority) && expectedState.equals(launch.launch),
    "launch authority + state PDA derivations are canonical",
  );

  console.log(`\nALL DEVNET E2E CHECKS PASSED (${passes})`);
  console.log(`explorer: https://explorer.solana.com/address/${market.publicKey.toBase58()}?cluster=devnet`);
  console.log(`nft mint (closed after burn): https://explorer.solana.com/address/${nft.publicKey.toBase58()}?cluster=devnet`);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
