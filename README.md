<div align="center">

# OpenPerps Position

**Bearer-instrument perpetual positions and vesting-backed launch liquidity on Solana.**

A trust-minimization layer over [OpenPerps](https://github.com/itsbenjiidunn/openperps-oss):
positions are issued as transferable SPL NFTs redeemable by burning,
market liquidity vests in from external token-lock platforms through a program escrow,
and every deployment is verifiable from chain data alone.

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](./LICENSE)
[![Program: Pinocchio](https://img.shields.io/badge/program-pinocchio-9cf.svg)](./program)
[![Engine: Percolator v16](https://img.shields.io/badge/engine-percolator%20v16-2ee6c2.svg)](https://github.com/itsbenjiidunn/openperps-oss)
[![SDK: TypeScript](https://img.shields.io/badge/sdk-%40opp--oss%2Fposition-3178c6.svg)](./sdk)

</div>

---

## Overview

OpenPerps Position restructures who holds the keys in a perp-market deployment. It adds
no market logic of its own: margining, funding, and liquidation stay in the
formally verified [Percolator](https://github.com/itsbenjiidunn/openperps-oss/tree/main/crates/engine)
engine, account handling stays in the OpenPerps wrapper. This wrapper replaces
every privileged keypair with a PDA and fixes the rules those PDAs follow:

- **Market authority is a PDA.** A launched market is administered by
  `[b"launch", market]`, a PDA of this program. No private key for the
  authority exists, so the complete set of administrative actions that can
  ever occur is this program's instruction list. There is no admin surface
  beyond it.
- **Liquidity enters only through a vesting escrow.** The market's
  counterparty liquidity is funded exclusively by sweeping a program escrow,
  the launch PDA's associated token account, which is the payout target of an
  external lock platform stream (Streamflow or any platform that settles to
  an ATA). The sweep is a permissionless crank. Deployer withdrawal is a
  single instruction gated by an immutable slot recorded at initialization
  (`0` disables it permanently).
- **Positions are bearer instruments.** Each position is owned by a
  `[b"position", nft_mint]` PDA whose sole access credential is a 1-of-1 SPL
  NFT. The holder of the NFT controls the position: transfer the NFT and the
  position transfers with it. Burning it triggers atomic close-out:
  flatten, settle, and pay principal plus PnL to the holder in one
  transaction. Redemption requires only the two on-chain programs; no
  frontend, keeper, or deployer needs to exist.
- **Deployments are self-auditing.** `auditDeployment()` grades any
  deployment from public state: program immutability, launch-record
  integrity, liquidity commitment schedule, and oracle configuration.
  `verifyStream()` validates the vesting stream, including whether the
  sender retained cancellation rights.

## Motivation

Two structural failures recur in token launches:

1. **Revocable liquidity.** Liquidity commitments are typically enforced by
   custody (the deployer's wallet) or by off-chain promises. Lock badges
   attest to a lock's existence, not to what happens on the path between the
   lock and the market.
2. **Frontend-coupled exit.** Positions are recorded on-chain but exercised
   through a hosted interface. When the interface disappears, unsophisticated
   holders lose their practical ability to exit.

OpenPerps Position addresses both at the protocol layer:

| Property | Conventional deployment | OpenPerps Position deployment |
|---|---|---|
| Market authority | deployer keypair | program PDA, no key material |
| Liquidity funding | deployer transfers at will | vesting escrow, permissionless sweep, single auditable path |
| Deployer withdrawal | operationally unrestricted | slot-gated at genesis, immutable, optionally disabled forever |
| Position custody | protocol-internal record | transferable SPL NFT (bearer instrument) |
| Exit path | hosted frontend | one instruction against immutable programs |
| Due diligence | disclosures | deterministic on-chain audit |

## Architecture

```
              external lock platform (e.g. Streamflow)
                              |
                              |  tokens vest on a public schedule
                              v
                 +------------------------+
                 |  escrow                |   ATA(launch PDA, mint):
                 |  program-owned         |   the only funding path
                 +------------------------+
                              |
                              |  SweepToHouse      permissionless crank
                              v
+-----------------------------------------------------------------+
|  OpenPerps market            authority = [b"launch", market]     |
|  counterparty liquidity      (Position PDA, no key exists)       |
|  (upstream "House" account)                                      |
+-----------------------------------------------------------------+
                              ^
                              |  OpenPosition / ClosePosition (CPI)
                              |
                 +------------------------+
                 |  position PDA          |   [b"position", nft_mint]
                 |  owns the portfolio    |
                 +------------------------+
                              ^
                              |  possession of the 1-of-1 NFT
                              |
                        holder wallet
```

Two seed families drive the whole system. `[b"launch", market]` is
simultaneously the launch record and the OpenPerps market authority.
`[b"position", nft_mint]` owns each position's engine portfolio. Positions
are stateless on the wrapper side: no registry, no per-position account;
`(nft_mint, market)` re-derives everything.

### Launch lifecycle

1. `InitLaunch` binds `(openperps_program, market, mint, escrow, deployer,
   reclaim_slot)` into the launch PDA. All fields are immutable.
2. Typed configuration proxies, deployer-gated, executed by the launch PDA
   via CPI: `ProxyInitMarket` (enforces coin-margin, `base = quote = mint`,
   and a MANUAL oracle on-chain), `ProxyCreateVault`,
   `ProxyCreateHouseVault`, `ProxySetOracleAuthority`,
   `ProxySetRiskConfig`, `ProxyActivateMarket`, and later
   `ProxySetDexPool` for oracle graduation to the verifiable DEX-EWMA path.
3. The deployer points a vesting stream at the launch PDA. From then on,
   market depth grows exactly as fast as the schedule unlocks:
   `SweepToHouse` moves whatever has vested from the escrow into the
   market's liquidity, and anyone can invoke it.
4. `ReclaimHouse` is the only instruction that moves value toward the
   deployer. It requires the genesis `reclaim_slot` to have passed
   (`0` = never) and remains subject to the engine's own solvency and
   open-interest constraints.

### Position lifecycle

```
OpenPosition                              ClosePosition (burn to redeem)
------------                              ------------------------------
verify the fresh 1-of-1 mint              verify: signer holds the NFT
mint the NFT to the holder                flatten via PlaceOrder (CPI)
revoke mint authority (supply fixed)      settle PnL (CPI)
create the PDA-owned portfolio (CPI)      withdraw principal + PnL
deposit collateral (CPI)                    to the holder (CPI)
place the order (CPI)                     burn the NFT
```

Close-out is engine-verified rather than client-trusted: the flatten
parameters are caller-supplied, but the upstream `Withdraw` rejects any
portfolio with open legs, so an incorrect close reverts atomically instead of
leaving a partial state. A position that was liquidated closes with
`size_q = 0` and redeems residual collateral.

## Authorization model

| Actor | Authorized | Not authorized |
|---|---|---|
| **Deployer** | pre-launch configuration through typed proxies; oracle relayer key selection; oracle graduation; reclaim after `reclaim_slot` | direct liquidity funding or withdrawal, shortening the reclaim schedule, touching positions, minting position NFTs, freezing any account |
| **Holder** | open, transfer, and burn-to-redeem their own position | any launch-level or liquidity operation |
| **Anyone** | `SweepToHouse`, full deployment audit | any value movement other than escrow to market liquidity |
| **No one** | | signing as the market authority outside this instruction set; re-minting a position; altering launch parameters |

Three implementation rules underpin the table:

1. **No caller-supplied CPI payloads.** Every proxied upstream instruction is
   re-encoded on-chain from typed fields (`opcpi.rs`). The byte layouts are
   pinned by unit tests that round-trip each encoding through the exact
   upstream revision this program builds against. A caller cannot route an
   unlisted instruction through the PDA's signature.
2. **Single funding path.** Tokens reach market liquidity only via the
   escrow ATA and the sweep, which invokes the upstream funding instruction
   so ledger accounting and token movement stay atomic.
3. **Freeze-authority rejection.** A position NFT mint must have zero
   decimals, zero supply, the position PDA as its only mint authority, and no
   freeze authority; otherwise the open reverts. Supply is fixed at exactly 1
   within the same instruction.

## Verification

```ts
import { auditDeployment, verifyStream } from "@opp-oss/position";

const report = await auditDeployment({ connection, positionProgram, openperpsProgram, market });
// report.checks:
//   programsExecutable   both programs exist and are executable
//   positionFrozen       position program is immutable (upgrade authority burned)
//   openperpsFrozen      OpenPerps program is immutable
//   launchRecord         binds this program, market, and the canonical escrow
//   seedCommitted        reclaim_slot == 0: liquidity committed permanently
//   oracleGraduated      a DEX pool is bound: the mark is verifiable on-chain
// report.launch: { creator, escrow, sweptTotal, escrowPending, reclaimSlot }

const stream = await verifyStream({ connection, streamId, expectedRecipient: launch, expectedMint: mint });
// stream.checks.cancelable.ok === false means the sender kept cancellation
// rights over the vesting schedule. Surface it; let users price it.
```

OpenPerps Position is distributed as a stack, not operated as a service. Any team can
deploy it, and no deployment asks to be trusted: integrators render the audit,
and the audit either holds or it does not.

## Quickstart

```ts
import {
  buildPositionLaunch, fetchLaunchRents, randomMarketGroupId,
  buildOpenPosition, fetchOpenRents, buildClosePosition, SIDE_LONG,
} from "@opp-oss/position";

// 1) Deploy a market whose authority is a PDA from genesis.
const rents = await fetchLaunchRents(connection, 1);
const launch = buildPositionLaunch({
  positionProgram, openperpsProgram,
  creator: wallet.publicKey,
  market: marketKeypair.publicKey,
  mint: tokenMint,
  marketGroupId: randomMarketGroupId(),
  assetSlotCapacity: 1,
  launchPriceAtoms: 100n,          // 6dp USD atoms
  oracleAuthority: relayerKey,
  reclaimSlot: 0n,                 // 0 = liquidity committed permanently
  rents,
});
// send launch.instructions (first chunk co-signed by marketKeypair),
// then point the vesting stream at launch.launch; sweeps are permissionless.

// 2) Open a position; the NFT is the position.
const open = buildOpenPosition({
  positionProgram, openperpsProgram,
  launch: launch.launch, market, mint: tokenMint,
  nftMint: nftKeypair.publicKey,
  holder: wallet.publicKey, holderToken,
  side: SIDE_LONG, assetIndex: 0,
  sizeQ: 5_000_000n, execPrice: markPrice, feeBps: 5n,
  depositAmount: 1_000_000n,
  rents: await fetchOpenRents(connection),
});

// 3) Burn to redeem, from any client, indefinitely.
const close = buildClosePosition({
  positionProgram, openperpsProgram,
  launch: launch.launch, market, mint: tokenMint,
  nftMint, holder: wallet.publicKey, holderToken, createHolderToken: true,
  side: 1 - SIDE_LONG, assetIndex: 0,
  sizeQ: 5_000_000n, execPrice: markPrice, feeBps: 5n,
  withdrawAmount: capitalAfterSettle,
});
```

## Repository layout

```
program/   on-chain program (Rust, Pinocchio, no_std)
           state.rs        launch account layout + SPL raw reads
           instruction.rs  12 instructions, offset-exact unpack
           opcpi.rs        typed re-encoders for every proxied upstream ix
           processor.rs    handlers: guards first, CPIs second
sdk/       @opp-oss/position (TypeScript)
           launch.ts       buildPositionLaunch + rent helpers
           position.ts     buildOpenPosition / buildClosePosition
           streamflow.ts   verifyStream (optional peer, lazy import)
           audit.ts        auditDeployment trust report
docs/      architecture and design notes
```

## Status

Version 0.1.0.

- **Verified:** host unit tests for the program and the SDK, including
  byte-for-byte round-trips of every proxied instruction through the pinned
  upstream decoder, and TS/Rust layout parity. CI runs both suites.
- **Pending:** SBF build, devnet deployment, an end-to-end integration run
  (launch, stream, sweep, open, burn-to-redeem), and external review. The
  upstream engine is formally verified; this wrapper is not yet audited. Do
  not deploy mainnet value against it at this stage.

Built on [Percolator](https://github.com/itsbenjiidunn/openperps-oss/tree/main/crates/engine)
by [@toly](https://x.com/aeyakovenko), through
[OpenPerps OSS](https://github.com/itsbenjiidunn/openperps-oss), pinned to a
reviewed revision. This wrapper adds no market logic on top of them; it only
determines key ownership.

## License

Apache-2.0.
