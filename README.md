<div align="center">

# OpenPerps Position

**Bearer-instrument perpetual positions and vesting-backed launch liquidity on Solana.
One builder and one user are a complete perp market.**

A trust-minimization layer over [OpenPerps](https://github.com/itsbenjiidunn/openperps-oss):
positions are issued as transferable Token-2022 NFTs with their metadata inside
the mint account, market liquidity vests in from external token-lock platforms
through a program escrow, redemption returns principal, PnL, and every lamport
of rent in one instruction, and every deployment is verifiable from chain data
alone.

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
  `[b"position", nft_mint]` PDA whose sole access credential is a 1-of-1
  Token-2022 NFT. The metadata lives INSIDE the mint account (TokenMetadata
  extension): no URI, no hosting, nothing off-chain. The holder of the NFT
  controls the position: transfer the NFT and the position transfers with it.
  Burning it triggers atomic close-out: flatten, settle, pay principal plus
  PnL to the holder, then close every account the position ever created (the
  mint included, via its MintCloseAuthority) and sweep the position PDA, so
  ALL rent returns to the holder. Redemption requires only the two on-chain
  programs; no frontend, keeper, or deployer needs to exist.
- **Deployments are self-auditing.** `auditDeployment()` grades any
  deployment from public state: program immutability, launch-record
  integrity, liquidity commitment schedule, and oracle configuration.
  `verifyStream()` validates the vesting stream, including whether the
  sender retained cancellation rights.

## Design stance

The deployer and the user stand on equal ground. A deployment has no admin
console, no privileged frontend, and no support channel that can do anything a
user cannot: positions sit in user wallets, liquidity sits behind a PDA on a
public vesting schedule, and every exit path is a permissionless instruction.
Trust is structural rather than reputational; the point of `auditDeployment`
is that nobody, including the deployer, has anything to attest to. A review
can still improve code quality, but no attestation is what stands between the
operator and user funds, because no operator power exists to attest about.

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

## Deployment models

Two first-class ways to run this, described operationally in
[docs/runbook.md](./docs/runbook.md): a **canonical shared deployment**
(one instance for everyone; multi-market, no global admin; upgrade authority
handed to a trusted custodian through a consented, on-chain ceremony with a
pre-announced burn fallback) and a **sovereign deployment**
(`scripts/deploy-sovereign.sh`: any builder deploys their own instance and
the script burns the upgrade authority in the same run, so the instance is
born ownerless). The `fullyRenounced` audit check renders either end state as
a single badge.

## The lifeboat CLI

Exits must not depend on anyone's infrastructure, so the SDK ships a CLI that
speaks only to an RPC endpoint:

```
POSITION_PROGRAM_ID=... OPENPERPS_PROGRAM_ID=... KEYPAIR=~/id.json \
  opp-position audit   <market>            # grade the deployment
  opp-position sweep   <market>            # permissionless liquidity crank
  opp-position inspect <market> <nftMint>  # read a position from chain
  opp-position close   <market> <nftMint>  # burn-to-close: payout + all rent
```

`close` derives everything from the NFT mint: it reads the open leg and the
mark from chain, flattens, settles, pays out, burns, and reclaims rent, in one
transaction, with no flags to get wrong.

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
           audit.ts        auditDeployment trust report + fetchLaunch
           cli.ts          the opp-position lifeboat CLI
           scripts/        devnet end-to-end integration
docs/      architecture, design notes, deployment runbook
```

## Status

Version 0.2.0.

- **Verified on devnet, end to end (16/16 checks).** Reference deployment
  `EXqq6mhAsUuXiFm3ZWjBharpfL2JEyBvs7EKBjukkMCN` against the OpenPerps devnet
  program `2TGY1iY2r4MKytwg5vir9CJnJrqgdZrzjF8LjNaiVnZ4`: launch with a PDA
  authority from genesis, escrow sweep credits ledger and tokens atomically,
  `ReclaimHouse` refused forever at `reclaim_slot = 0`, a position opened as
  a Token-2022 NFT with metadata inside the mint, and burn-to-close paid
  principal minus fees to the atom, closed the mint, both token accounts,
  and swept the position PDA to zero lamports
  (`sdk/scripts/devnet-e2e.ts`).
- **Verified on host:** byte-for-byte round-trips of every proxied
  instruction through the pinned upstream decoder, tag/seed/id parity tests,
  TLV whitelist tests, TS/Rust layout parity. CI runs both suites.
- **Known cost:** the engine portfolio account cannot be closed upstream yet,
  so its rent is stranded per position; an upstream `ClosePortfolio` is the
  planned fix.
- The devnet reference keeps its upgrade authority for iteration, and the
  audit says so loudly. A production deployment burns both authorities; see
  [docs/runbook.md](./docs/runbook.md) for why that single step is what makes
  "the deployer can quit but can never touch or block user funds" literally
  true.

Built on [Percolator](https://github.com/itsbenjiidunn/openperps-oss/tree/main/crates/engine)
by [@toly](https://x.com/aeyakovenko), through
[OpenPerps OSS](https://github.com/itsbenjiidunn/openperps-oss), pinned to a
reviewed revision. This wrapper adds no market logic on top of them; it only
determines key ownership.

## License

Apache-2.0.
