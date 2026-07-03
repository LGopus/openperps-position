#!/usr/bin/env node
/// The lifeboat CLI: everything a holder or a stranger needs, with no
/// frontend, no keeper, and no cooperation from anyone.
///
///   opp-position audit   <market>              grade the deployment
///   opp-position sweep   <market>              permissionless liquidity crank
///   opp-position inspect <market> <nftMint>    read a position from chain
///   opp-position close   <market> <nftMint>    burn-to-close: flatten, settle,
///                                              pay out, burn, reclaim rent
///
/// Env: POSITION_PROGRAM_ID (required), OPENPERPS_PROGRAM_ID (required),
///      RPC_URL (default devnet), KEYPAIR (path; required for sweep/close),
///      FEE_BPS (default 5).

import { readFileSync } from "node:fs";
import {
  ComputeBudgetProgram,
  Connection,
  Keypair,
  PublicKey,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import { decodePortfolioSummary, fetchMarketState, portfolioPda } from "@opp-oss/sdk";

import { launchPda, launchStatePda, positionPda, ata } from "./pda.js";
import { sweepToHouseIx } from "./instructions.js";
import { buildClosePosition } from "./position.js";
import { auditDeployment, fetchLaunch } from "./audit.js";
import { housePortfolioPda, VAULT_SEED } from "@opp-oss/sdk";

function env(name: string, fallback?: string): string {
  const v = process.env[name] ?? fallback;
  if (!v) {
    console.error(`missing env ${name}`);
    process.exit(1);
  }
  return v;
}

function keypair(): Keypair {
  return Keypair.fromSecretKey(
    Uint8Array.from(JSON.parse(readFileSync(env("KEYPAIR"), "utf8")) as number[]),
  );
}

async function main(): Promise<void> {
  const [cmd, marketArg, nftArg] = process.argv.slice(2);
  if (!cmd || !marketArg) {
    console.error("usage: opp-position <audit|sweep|inspect|close> <market> [nftMint]");
    process.exit(1);
  }
  const connection = new Connection(env("RPC_URL", "https://api.devnet.solana.com"), "confirmed");
  const positionProgram = new PublicKey(env("POSITION_PROGRAM_ID"));
  const openperpsProgram = new PublicKey(env("OPENPERPS_PROGRAM_ID"));
  const market = new PublicKey(marketArg);

  if (cmd === "audit") {
    const report = await auditDeployment({ connection, positionProgram, openperpsProgram, market });
    for (const [k, c] of Object.entries(report.checks)) {
      console.log(`${c.ok ? "ok " : "!! "} ${k}: ${c.detail}`);
    }
    if (report.launch) {
      console.log(`launch: escrow=${report.launch.escrow} sweptTotal=${report.launch.sweptTotal} pending=${report.launch.escrowPending} reclaimSlot=${report.launch.reclaimSlot}`);
    }
    process.exit(report.ok ? 0 : 2);
  }

  const launch = await fetchLaunch(connection, positionProgram, market);
  if (!launch) {
    console.error("no launch record for this market");
    process.exit(1);
  }
  const [launchState] = launchStatePda(positionProgram, market);
  const [launchAuthority] = launchPda(positionProgram, market);
  const [housePortfolio] = housePortfolioPda(openperpsProgram, market);
  const [vaultToken] = PublicKey.findProgramAddressSync(
    [VAULT_SEED, market.toBuffer()],
    openperpsProgram,
  );

  if (cmd === "sweep") {
    const payer = keypair();
    const ix = sweepToHouseIx({
      positionProgram,
      launch: launchState,
      launchAuthority,
      escrow: launch.escrow,
      market,
      housePortfolio,
      vaultToken,
      openperpsProgram,
    });
    const sig = await sendAndConfirmTransaction(
      connection,
      new Transaction().add(ComputeBudgetProgram.setComputeUnitLimit({ units: 400_000 }), ix),
      [payer],
    );
    console.log(`swept: ${sig}`);
    return;
  }

  if (cmd === "inspect" || cmd === "close") {
    if (!nftArg) {
      console.error("nftMint required");
      process.exit(1);
    }
    const nftMint = new PublicKey(nftArg);
    const [position] = positionPda(positionProgram, nftMint);
    const [portfolio] = portfolioPda(openperpsProgram, position, market);
    const acc = await connection.getAccountInfo(portfolio);
    if (!acc) {
      console.error("no portfolio for this position (already closed?)");
      process.exit(1);
    }
    const summary = decodePortfolioSummary(acc.data);
    const leg = summary.positions[0];
    const { markPrice } = await fetchMarketState(connection, market, leg?.assetIndex ?? 0);
    console.log(`position ${position.toBase58()}`);
    console.log(`  capital: ${summary.capital}`);
    console.log(`  pnl:     ${summary.pnl}`);
    console.log(`  legs:    ${JSON.stringify(summary.positions.map((p) => ({ asset: p.assetIndex, side: p.side, sizeQ: String(p.sizeQ) })))}`);
    console.log(`  mark:    ${markPrice}`);
    if (cmd === "inspect") return;

    const payer = keypair();
    const feeBps = BigInt(env("FEE_BPS", "5"));
    const sizeQ = leg?.sizeQ ?? 0n;
    const flipSide = leg ? 1 - leg.side : 0;
    // Withdraw everything the flatten leaves behind: capital minus the close
    // fee (engine formula: notional * fee_bps / 10^4, notional at the mark).
    const closeFee = leg ? (sizeQ * markPrice * feeBps) / (10_000n * 1_000_000n) : 0n;
    const withdraw = summary.capital > closeFee ? summary.capital - closeFee : 0n;
    const [holderToken] = ata(payer.publicKey, launch.mint);
    const ixs = buildClosePosition({
      positionProgram,
      openperpsProgram,
      launch: launchState,
      market,
      mint: launch.mint,
      nftMint,
      holder: payer.publicKey,
      holderToken,
      createHolderToken: true,
      side: flipSide,
      assetIndex: leg?.assetIndex ?? 0,
      sizeQ,
      execPrice: markPrice,
      feeBps,
      withdrawAmount: withdraw,
    });
    const sig = await sendAndConfirmTransaction(
      connection,
      new Transaction().add(ComputeBudgetProgram.setComputeUnitLimit({ units: 900_000 }), ...ixs),
      [payer],
    );
    console.log(`closed: ${sig}`);
    console.log(`paid out ${withdraw} atoms to ${holderToken.toBase58()}; NFT burned, all rent reclaimed`);
    return;
  }

  console.error(`unknown command: ${cmd}`);
  process.exit(1);
}

main().catch((e) => {
  console.error(e instanceof Error ? e.message : e);
  process.exit(1);
});
