/// The trust report: "do not trust the deployer, verify the deployment".
///
/// Position is a stack, not a hosted product; anyone can deploy it. This
/// module lets ANY frontend, aggregator, or user grade a deployment from
/// nothing but public chain data: are the programs frozen, is the launch
/// record intact, how much has streamed into the House, can the creator ever
/// pull the seed, has the oracle graduated to a verifiable source.

import { PublicKey, type Connection } from "@solana/web3.js";
import { dexPoolPda, oracleAuthorityPda, houseLockPda } from "@opp-oss/sdk";

import { launchPda, launchStatePda, escrowAta } from "./pda.js";

const BPF_UPGRADEABLE_LOADER = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");

export interface AuditCheck {
  ok: boolean;
  detail: string;
}

export interface UpgradeAuthorityInfo {
  loader: string;
  /// null = immutable (authority burned or a non-upgradeable loader).
  upgradeAuthority: string | null;
}

export interface TrustReport {
  ok: boolean;
  checks: Record<string, AuditCheck>;
  positionProgram: UpgradeAuthorityInfo | null;
  openperpsProgram: UpgradeAuthorityInfo | null;
  launch: {
    address: string;
    creator: string;
    mint: string;
    escrow: string;
    reclaimSlot: bigint;
    sweptTotal: bigint;
    escrowPending: bigint;
  } | null;
}

async function programUpgradeAuthority(
  connection: Connection,
  programId: PublicKey,
): Promise<UpgradeAuthorityInfo | null> {
  const acc = await connection.getAccountInfo(programId);
  if (!acc || !acc.executable) return null;
  if (!acc.owner.equals(BPF_UPGRADEABLE_LOADER)) {
    return { loader: acc.owner.toBase58(), upgradeAuthority: null };
  }
  // Upgradeable loader Program account: [u32 tag=2][programdata pubkey]
  const programData = new PublicKey(acc.data.subarray(4, 36));
  const pd = await connection.getAccountInfo(programData);
  if (!pd) return { loader: acc.owner.toBase58(), upgradeAuthority: null };
  // ProgramData account: [u32 tag=3][u64 slot][option<pubkey> authority]
  const hasAuthority = pd.data[12] === 1;
  return {
    loader: acc.owner.toBase58(),
    upgradeAuthority: hasAuthority ? new PublicKey(pd.data.subarray(13, 45)).toBase58() : null,
  };
}

/// Decoded launch record (mirror of the on-chain layout, program/src/state.rs).
export interface LaunchRecord {
  openperpsProgram: PublicKey;
  market: PublicKey;
  mint: PublicKey;
  escrow: PublicKey;
  creator: PublicKey;
  reclaimSlot: bigint;
  createdSlot: bigint;
  sweptTotal: bigint;
}

/// Fetch + decode a market's launch record, or null when none exists.
export async function fetchLaunch(
  connection: Connection,
  positionProgram: PublicKey,
  market: PublicKey,
): Promise<LaunchRecord | null> {
  const [addr] = launchStatePda(positionProgram, market);
  const acc = await connection.getAccountInfo(addr);
  if (!acc || !acc.owner.equals(positionProgram)) return null;
  return parseLaunch(acc.data) as LaunchRecord | null;
}

/// Mirror of the on-chain `Launch` layout (see program/src/state.rs).
function parseLaunch(data: Uint8Array) {
  const dv = new DataView(data.buffer, data.byteOffset);
  const disc = new TextDecoder().decode(data.subarray(0, 8));
  if (disc !== "OPLAUNCH" || data[8] !== 1) return null;
  return {
    openperpsProgram: new PublicKey(data.subarray(16, 48)),
    market: new PublicKey(data.subarray(48, 80)),
    mint: new PublicKey(data.subarray(80, 112)),
    escrow: new PublicKey(data.subarray(112, 144)),
    creator: new PublicKey(data.subarray(144, 176)),
    reclaimSlot: dv.getBigUint64(176, true),
    createdSlot: dv.getBigUint64(184, true),
    sweptTotal: dv.getBigUint64(192, true),
  };
}

export interface AuditInput {
  connection: Connection;
  positionProgram: PublicKey;
  openperpsProgram: PublicKey;
  market: PublicKey;
}

export async function auditDeployment(input: AuditInput): Promise<TrustReport> {
  const { connection, positionProgram, openperpsProgram, market } = input;
  const checks: Record<string, AuditCheck> = {};

  const [pbInfo, opInfo] = await Promise.all([
    programUpgradeAuthority(connection, positionProgram),
    programUpgradeAuthority(connection, openperpsProgram),
  ]);
  checks.programsExecutable = {
    ok: pbInfo !== null && opInfo !== null,
    detail:
      pbInfo && opInfo
        ? "both programs exist and are executable"
        : "a program account is missing or not executable",
  };
  checks.positionFrozen = {
    ok: pbInfo?.upgradeAuthority == null,
    detail: pbInfo?.upgradeAuthority
      ? `position program is UPGRADEABLE by ${pbInfo.upgradeAuthority}: every guarantee below is revocable`
      : "position program is immutable",
  };
  checks.openperpsFrozen = {
    ok: opInfo?.upgradeAuthority == null,
    detail: opInfo?.upgradeAuthority
      ? `OpenPerps program is UPGRADEABLE by ${opInfo.upgradeAuthority}: every guarantee below is revocable`
      : "OpenPerps program is immutable",
  };

  // The launch record lives at the state PDA; the authority PDA owns the escrow.
  const [launchAddr] = launchStatePda(positionProgram, market);
  const [launchAuthority] = launchPda(positionProgram, market);
  const launchAcc = await connection.getAccountInfo(launchAddr);
  let launch: TrustReport["launch"] = null;
  if (launchAcc && launchAcc.owner.equals(positionProgram)) {
    const parsed = parseLaunch(launchAcc.data);
    if (parsed) {
      const [expectedEscrow] = escrowAta(launchAuthority, parsed.mint);
      let escrowPending = 0n;
      try {
        const bal = await connection.getTokenAccountBalance(parsed.escrow);
        escrowPending = BigInt(bal.value.amount);
      } catch {
        // escrow may be unfunded yet; pending stays 0
      }
      launch = {
        address: launchAddr.toBase58(),
        creator: parsed.creator.toBase58(),
        mint: parsed.mint.toBase58(),
        escrow: parsed.escrow.toBase58(),
        reclaimSlot: parsed.reclaimSlot,
        sweptTotal: parsed.sweptTotal,
        escrowPending,
      };
      checks.launchRecord = {
        ok: parsed.openperpsProgram.equals(openperpsProgram) && parsed.market.equals(market) && parsed.escrow.equals(expectedEscrow),
        detail: "launch record binds this OpenPerps program, market, and the canonical escrow",
      };
      checks.seedCommitted = {
        ok: parsed.reclaimSlot === 0n,
        detail:
          parsed.reclaimSlot === 0n
            ? "the House seed is committed FOREVER (reclaim_slot = 0)"
            : `the creator can reclaim the House seed after slot ${parsed.reclaimSlot}`,
      };
    } else {
      checks.launchRecord = { ok: false, detail: "launch account exists but does not parse" };
    }
  } else {
    checks.launchRecord = { ok: false, detail: "no launch record at the canonical PDA" };
  }

  // Oracle posture: a bound DEX pool config means the market graduated from
  // the MANUAL relayer to the verifiable on-chain price path.
  const [dexPool] = dexPoolPda(openperpsProgram, market);
  const [oracleAuth] = oracleAuthorityPda(openperpsProgram, market);
  const [houseLock] = houseLockPda(openperpsProgram, market);
  const [dexAcc, oracleAcc, lockAcc] = await Promise.all([
    connection.getAccountInfo(dexPool),
    connection.getAccountInfo(oracleAuth),
    connection.getAccountInfo(houseLock),
  ]);
  checks.oracleGraduated = {
    ok: dexAcc !== null,
    detail: dexAcc
      ? "a DEX pool is bound: the mark comes from a verifiable on-chain source"
      : "MANUAL oracle: a relayer key moves the mark (within engine bounds) until graduation",
  };
  checks.oracleAuthorityRotated = {
    ok: oracleAcc !== null,
    detail: oracleAcc
      ? "a per-market oracle authority is set on-chain"
      : "no per-market oracle authority PDA (relayer defaults apply)",
  };
  checks.houseLock = {
    ok: true,
    detail: lockAcc ? "an upstream house-lock timelock also exists" : "no upstream house-lock (the position reclaim gate still applies)",
  };

  // The aggregate a frontend can render as one badge: nothing about this
  // market is revocable by anyone. All layers must hold at once: both
  // programs immutable, the liquidity seed committed forever, and the mark
  // sourced from a verifiable pool rather than a relayer key.
  checks.fullyRenounced = {
    ok:
      pbInfo !== null &&
      pbInfo.upgradeAuthority == null &&
      opInfo !== null &&
      opInfo.upgradeAuthority == null &&
      checks.seedCommitted?.ok === true &&
      checks.oracleGraduated?.ok === true,
    detail:
      "programs immutable + seed committed forever + verifiable oracle: no revocable power exists over this market",
  };

  const ok = Object.values(checks).every((c) => c.ok);
  return { ok, checks, positionProgram: pbInfo, openperpsProgram: opInfo, launch };
}
