# Architecture

OpenPerps Position is an ownership layer over an OpenPerps deployment. This document is
the engineering companion to the README: exact PDAs, account tables, CPI
flows, and the reasoning behind the design rules.

## Programs and trust boundaries

Three programs participate; only one is written here.

| Program | Role | Trust |
|---|---|---|
| Percolator engine | margin, funding, liquidation, solvency (`V >= C_tot + I`) | formally verified upstream, vendored unmodified by OpenPerps |
| OpenPerps wrapper | accounts, instruction surface, oracle + risk guards | reviewed upstream; Position pins an exact git revision |
| Position wrapper (this repo) | key ownership: market authority + position owners are PDAs | host-tested; not yet externally reviewed |

The wrapper never parses engine state and never re-implements a risk rule. If a
close is wrong, the ENGINE reverts it; Position only needs to be right about
who may sign what.

## PDAs

| Seeds | Owner program | Purpose |
|---|---|---|
| `[b"launch", market]` | System (data-free) | the launch AUTHORITY: OpenPerps market authority + escrow owner. Kept data-free on purpose: the upstream program pays rent out of the authority via System transfers, and System refuses a transfer whose source carries data |
| `[b"state", market]` | Position | the launch record (immutable bindings + reclaim policy) |
| `[b"position", nft_mint]` | Position (derivation only, data-free) | position owner (one per position NFT) |
| `ATA(launch authority, mint)` | SPL Token | the escrow: stream target and only liquidity funding door |
| `[b"portfolio", position, market]` | OpenPerps | the position's engine portfolio |

The launch PDA signs upstream as the market authority via
`invoke_signed([b"launch", market, bump])`. A position PDA signs via
`invoke_signed([b"position", nft_mint, bump])`. Neither key exists outside the
runtime.

## Launch state (200 bytes, offset-exact)

```
0   discriminator      "OPLAUNCH"
8   version            1
9   launch_bump
10  reserved (6)
16  openperps_program  Pubkey
48  market             Pubkey
80  mint               Pubkey
112 escrow             Pubkey (ATA of the launch PDA)
144 creator            Pubkey
176 reclaim_slot       u64   0 = never reclaimable; immutable
184 created_slot       u64
192 swept_total        u64   lifetime escrow -> House, informational
```

Positions have no Position-side account at all. `(nft_mint, market)`
re-derives the position PDA and the portfolio; genuineness follows from the
fact that only this program can ever have signed as that PDA, so only
`OpenPosition` could have created that portfolio and minted that NFT.

## Instruction set

| # | Instruction | Gate | Effect |
|---|---|---|---|
| 0 | `InitLaunch` | creator signs | create + bind the launch record |
| 1 | `ProxyInitMarket` | creator | CPI `InitMarket`; forces base = quote = launch mint (coin-margin) and MANUAL oracle |
| 2 | `ProxyCreateVault` | creator | CPI `CreateVault` (PDA pays, creator tops up in-ix) |
| 3 | `ProxyCreateHouseVault` | creator | CPI `CreateHouseVault` |
| 4 | `ProxySetOracleAuthority` | creator | CPI `SetOracleAuthority` (the MANUAL relayer key) |
| 5 | `ProxyActivateMarket` | creator | CPI `ActivateMarket` at the launch price |
| 6 | `ProxySetRiskConfig` | creator | CPI `SetRiskConfig` (OI cap, stale pause, spread) |
| 7 | `ProxySetDexPool` | creator | CPI `SetDexPool` (oracle graduation, one-way upstream) |
| 8 | `SweepToHouse` | **none** | CPI `FundHouseVault(escrow balance)` |
| 9 | `ReclaimHouse` | creator AND `slot >= reclaim_slot != 0` | CPI `WithdrawHouseVault` |
| 10 | `OpenPosition` | holder signs | mint NFT, fix supply, create portfolio, deposit, place order |
| 11 | `ClosePosition` | holder holds the NFT | flatten, settle, withdraw to holder, burn NFT |

Full account tables live as doc comments on `program/src/instruction.rs` and
are mirrored 1:1 by the SDK builders.

## Design rules and their reasons

**Typed proxies, never raw bytes.** A generic "execute as the launch PDA"
instruction would be a confused-deputy machine: anyone able to reach it could
route `WithdrawHouseVault` through the PDA's signature. Instead each proxy
re-encodes its upstream payload on-chain from typed fields (`opcpi.rs`), and
`cargo test` round-trips every encoder through the PINNED upstream decoder.
The absence of a `FundHouseVault` proxy for arbitrary sources and of any
`WithdrawHouseVault` path other than `ReclaimHouse` is the security property.

**The escrow is an ATA on purpose.** Lock platforms (Streamflow and peers)
pay out to the recipient's associated token account. Making
`ATA(launch, mint)` the canonical escrow means "point your stream at the
launch PDA" is the entire integration, including their automatic-withdrawal
bots. The sweep then reads the plain SPL `amount` field: platform-agnostic by
construction, and donations (a creator topping the House up voluntarily) take
the same auditable path.

**Ledger before tokens.** Tokens must never reach the vault without the
engine ledger seeing them, or solvency accounting breaks. The sweep therefore
CPIs `FundHouseVault` (which transfers AND credits atomically) rather than
transferring into the vault.

**Stateless positions.** No per-position account means no registry to
corrupt, no rent to strand, nothing to migrate, and the NFT alone is the
source of truth. The cost: the launch account must be passed to open/close so
the OpenPerps program identity can be pinned (a stateless close against a
caller-chosen fake program could burn a position without releasing funds,
stranding the position forever; the binding check makes that impossible).

**Engine-verified close.** `ClosePosition` takes flatten parameters from the
caller because reading engine internals from a foreign program is fragile.
Correctness is delegated to the engine: `Withdraw` refuses while legs are
open, `PlaceOrder` bounds `exec_price` against the mark, and `SettlePnl` is
upstream-permissionless. A bad close cannot steal or strand; it can only
revert. The one caller responsibility that remains: pass `withdraw_amount`
equal to the full post-settle capital, or leave dust behind in a portfolio
whose position is burned (the SDK computes it; the program cannot, without
parsing engine state, and refuses to pretend otherwise).

**Freeze-authority refusal.** A position NFT with a freeze authority would
let a third party freeze the holder's token account and block burn-to-close.
`verify_position_mint` refuses any mint with a freeze authority, non-zero
supply or decimals, or a mint authority other than the position PDA, and the
open immediately revokes the mint authority after minting exactly 1.

## What the creator can still do (read before integrating)

The design minimizes trust, it does not eliminate every power. On a MANUAL market the oracle
authority moves the mark inside the engine's per-slot bounds; the creator
picks that key at launch. `ProxySetRiskConfig` and `ProxySetDexPool` remain
creator-callable after launch. All of it is visible on-chain and surfaced by
`auditDeployment` (oracle graduated or not, seed committed or reclaimable,
programs frozen or upgradeable). Integrators should render the report, not
assume it.

## Failure modes considered

| Scenario | Outcome |
|---|---|
| A stranger donates dust to the staging token account to wedge the close | the close drains any balance to the holder before closing the account; un-wedgeable |
| Frontend, keeper, and creator all disappear | positions close via `ClosePosition` from any client; sweeps keep working |
| Creator tries to drain the House | no path: funding is escrow-only, withdrawal is `ReclaimHouse` (slot-gated) + engine solvency/OI rules |
| Creator cancels the stream | only possible if the stream was created cancelable; `verifyStream` flags exactly that before anyone trades |
| Malicious client sends a partial flatten to `ClosePosition` | upstream `Withdraw` sees open legs; the whole transaction reverts; the position survives |
| Position NFT sent to another wallet | that wallet now owns the position (bearer semantics, by design) |
| Position NFT burned outside `ClosePosition` | the holder destroyed their own claim; funds remain in the portfolio, unreachable. Do not burn position NFTs by hand |
| Deployer keeps the program upgradeable | every guarantee is revocable; `auditDeployment` reports it as the first two checks |

## Verification status

- `cargo test`: state round-trips, unpack fuzz cases, and byte-parity of all
  14 upstream encodings against the pinned `openperps-program` decoder.
- `npm test` (sdk): TS encoder layouts against the same offsets, PDA
  canonicality.
- Devnet end-to-end (16/16): `sdk/scripts/devnet-e2e.ts` against the live
  reference deployments; see the README status section for the exact claims
  each check proves.
