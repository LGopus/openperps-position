<div align="center">

# OPP Passbook

**A savings passbook for onchain leverage.**

Launch a token whose liquidity streams in from a public lock.
Trade it through positions that live in your wallet as burnable bearer NFTs.
Verify all of it from chain data alone.

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](./LICENSE)
[![Program: Pinocchio](https://img.shields.io/badge/program-pinocchio-9cf.svg)](./program)
[![Engine: Percolator v16](https://img.shields.io/badge/engine-percolator%20v16-2ee6c2.svg)](https://github.com/itsbenjiidunn/openperps-oss)
[![SDK: TypeScript](https://img.shields.io/badge/sdk-%40opp--oss%2Fpassbook-3178c6.svg)](./sdk)

</div>

---

Your grandmother had a passbook. A small book from the bank: the deposit was
written in it, the interest accrued to it, and whoever walked in holding it
could close the account and take the money. No account manager needed to
approve it. No branch needed to stay open.

OPP Passbook does that for perp positions.

Open a position and it is issued as a **1-of-1 NFT in your wallet**. Hold it,
send it, sell it: whoever holds the passbook holds the trade. Burn it and the
program flattens the position, settles the PnL, and pays principal plus profit
or loss straight to the holder. The website can die, the market creator can
vanish, the keeper can stop: the passbook still redeems, because redemption is
a single instruction against two immutable programs.

## The problem it exists to solve

Token launches die at the same two cliffs:

1. **The liquidity cliff.** The creator seeds a market, waits for the lock to
   look credible, then pulls it. Or never locks at all. Every "locked
   liquidity" badge is only as good as the platform behind it and the path the
   tokens take afterward.
2. **The exit cliff.** Positions live behind a frontend. When the frontend
   goes, so does the average holder's ability to exit, even when the funds are
   technically still onchain.

Passbook removes both cliffs **structurally**, not contractually:

|  | The usual way | The Passbook way |
|---|---|---|
| Market authority | the creator's wallet | a PDA. No human holds the key, ever |
| House liquidity | deposited (and withdrawable) by the creator | streamed from an **external lock platform** into a program escrow, swept onward by anyone |
| Creator exit | whenever the House is flat | a slot fixed at birth, `0` = never, immutable |
| Your position | a row behind a website | a **bearer NFT** in your wallet |
| Your exit | the frontend's close button | **burn the passbook**, get paid by the program |
| Trust | the team's word | `auditDeployment()`: grade any deployment from chain data |

## Architecture

Passbook is an **ownership layer**, not an exchange. It contains zero risk
logic. The [Percolator](https://github.com/itsbenjiidunn/openperps-oss/tree/main/crates/engine)
engine (formally verified upstream) prices, margins, and liquidates; the
[OpenPerps](https://github.com/itsbenjiidunn/openperps-oss) wrapper owns the
accounts; Passbook owns the **keys**:

```
                 Streamflow / any lock platform
                            |
                            |  tokens vest on a public, inspectable schedule
                            v
                 +---------------------+
                 |  escrow             |   ATA of the launch PDA:
                 |  (program-owned)    |   the ONLY funding door
                 +---------------------+
                            |
                            |  SweepToHouse    <- permissionless crank
                            v
+---------------------------------------------------------------+
|  OpenPerps market            authority = [b"launch", market]   |
|                                          (a Passbook PDA)      |
|   House <- traders long/short against it, engine-enforced      |
+---------------------------------------------------------------+
                            ^
                            |  OpenPassbook / ClosePassbook (CPI)
                            |
                 +---------------------+
                 |  position PDA       |   [b"passbook", nft_mint]
                 |  owns the portfolio |
                 +---------------------+
                            ^
                            |  possession of the 1-of-1 NFT
                            |
                       your wallet
```

Two seeds run the whole system:

- `[b"launch", market]` is the launch record **and the OpenPerps market
  authority**. Because the authority is a PDA, the complete list of powers
  that will ever exist for the market is the instruction list of this program.
  There is no admin surface to leak.
- `[b"passbook", nft_mint]` owns each position's portfolio. Positions are
  **stateless** on the Passbook side: no registry, no position account, just
  the NFT and the math to re-derive everything from it.

### The launch lifecycle

```
creator                                    anyone            lock platform
   |                                          |                   |
   |  InitLaunch (binds market, mint,         |                   |
   |  escrow, reclaim policy; all immutable)  |                   |
   |  ProxyInitMarket   (coin-margin +        |                   |
   |  MANUAL oracle, enforced on-chain)       |                   |
   |  ProxyCreateVault / ProxyCreateHouse     |                   |
   |  ProxySetOracleAuthority / RiskConfig    |                   |
   |  ProxyActivateMarket (price, go live)    |                   |
   |                                          |                   |
   |  creates the stream ---------------------------------------> |
   |                                          |    vests into the escrow
   |                                          |  SweepToHouse     |
   |                                          |  (again and again)|
   v                                          v                   v
        depth grows exactly as fast as the lock unlocks
```

The creator configures the market through typed, whitelisted proxies and then
**cannot touch the value**. `SweepToHouse` is permissionless. The single exit,
`ReclaimHouse`, is gated by a slot recorded at birth (and by the engine's own
open-interest and solvency rules on top).

### The position lifecycle

```
OpenPassbook                              ClosePassbook (burn-to-close)
------------                              -----------------------------
mint 1-of-1 NFT to holder                 verify: signer holds the NFT
revoke mint authority (supply fixed)      flatten via PlaceOrder (CPI)
create PDA-owned portfolio (CPI)          settle PnL (CPI)
deposit collateral (CPI)                  withdraw principal + PnL
place the order (CPI)                        to the holder (CPI)
                                          burn the NFT
```

The close is **engine-verified, not client-trusted**: the flatten parameters
come from the caller, but `Withdraw` upstream refuses while any leg is open,
so a wrong or malicious close simply reverts. A liquidated position closes
with `size_q = 0` and redeems whatever capital remains.

## The security model, in one table

| Actor | Can | Cannot |
|---|---|---|
| **Creator** | configure the market pre-launch (typed proxies), set the MANUAL relayer key, graduate the oracle, reclaim after `reclaim_slot` | fund or defund the House directly, withdraw before the slot, shorten the slot, touch any position, mint passbooks, freeze anything |
| **Holder** | open, hold, transfer, sell, and burn-to-close their passbook | touch the House, other positions, or the launch |
| **Anyone** | `SweepToHouse`, audit the deployment | move value anywhere but escrow to House |
| **No one** | | sign as the market authority outside this instruction set, cancel a non-cancelable stream, un-fix a passbook's supply |

Three deliberate design rules underneath it:

1. **No caller-supplied CPI bytes.** Every proxied OpenPerps instruction is
   re-encoded on-chain from typed fields, and the byte layouts are pinned by
   unit tests against the exact upstream revision this program builds against.
   Nothing else can be smuggled through the PDA's signature.
2. **One funding door.** Tokens reach the House only through the escrow ATA,
   which is exactly where a lock platform's stream lands. Credibility comes
   from the lock being public on a neutral platform, and from the path after
   it being permissionless.
3. **Freezable passbooks are refused.** The NFT mint must have zero decimals,
   zero supply, the position PDA as its only authority, and **no freeze
   authority**, or the open reverts.

## Verify, don't trust

```ts
import { auditDeployment } from "@opp-oss/passbook";

const report = await auditDeployment({ connection, passbookProgram, openperpsProgram, market });
// report.checks:
//   programsExecutable      both programs exist and are executable
//   passbookFrozen          passbook program is immutable
//   openperpsFrozen         OpenPerps program is immutable
//   launchRecord            binds this program, market, and the canonical escrow
//   seedCommitted           the House seed is committed FOREVER (reclaim_slot = 0)
//   oracleGraduated         a DEX pool is bound: the mark is verifiable
//   ...
// report.launch: { creator, escrow, sweptTotal, escrowPending, reclaimSlot }
```

And the stream itself:

```ts
import { verifyStream } from "@opp-oss/passbook";

const stream = await verifyStream({
  connection,
  streamId,
  expectedRecipient: launch, // the launch PDA
  expectedMint: mint,
});
// stream.checks.cancelable.ok === false means the creator kept a kill switch.
// Render the report. Let users decide with their eyes open.
```

Passbook is a **stack, not a service**. Anyone can deploy it; nobody has to
trust a deployer, because every deployment grades itself.

## Quickstart

```ts
import {
  buildPassbookLaunch, fetchLaunchRents, randomMarketGroupId,
  buildOpenPassbook, fetchOpenRents, buildClosePassbook, SIDE_LONG,
} from "@opp-oss/passbook";

// 1) Launch: a coin-margin perp market whose authority is a PDA from block one.
const rents = await fetchLaunchRents(connection, 1);
const launch = buildPassbookLaunch({
  passbookProgram, openperpsProgram,
  creator: wallet.publicKey,
  market: marketKeypair.publicKey,
  mint: tokenMint,
  marketGroupId: randomMarketGroupId(),
  assetSlotCapacity: 1,
  launchPriceAtoms: 100n,          // $0.0001 in 6dp USD atoms
  oracleAuthority: relayerKey,
  reclaimSlot: 0n,                 // 0 = the seed is committed forever
  rents,
});
// send launch.instructions (first chunk co-signed by marketKeypair),
// then point a Streamflow stream at launch.launch and let anyone sweep.

// 2) Open a position as a passbook.
const open = buildOpenPassbook({
  passbookProgram, openperpsProgram,
  launch: launch.launch, market, mint: tokenMint,
  nftMint: nftKeypair.publicKey,
  holder: wallet.publicKey, holderToken,
  side: SIDE_LONG, assetIndex: 0,
  sizeQ: 5_000_000n, execPrice: markPrice, feeBps: 5n,
  depositAmount: 1_000_000n,
  rents: await fetchOpenRents(connection),
});
// one transaction, signed by the holder + nftKeypair. The NFT is the position.

// 3) Burn-to-close, from any client, forever.
const close = buildClosePassbook({
  passbookProgram, openperpsProgram,
  launch: launch.launch, market, mint: tokenMint,
  nftMint, holder: wallet.publicKey, holderToken, createHolderToken: true,
  side: 1 - SIDE_LONG, assetIndex: 0,
  sizeQ: 5_000_000n, execPrice: markPrice, feeBps: 5n,
  withdrawAmount: capitalAfterSettle,
});
```

## Repository layout

```
program/   the on-chain program (Rust, Pinocchio, no_std)
           state.rs        Launch layout + SPL raw reads
           instruction.rs  12 instructions, offset-exact unpack
           opcpi.rs        typed re-encoders for every proxied upstream ix
           processor.rs    handlers: guards first, CPIs second
sdk/       @opp-oss/passbook (TypeScript)
           launch.ts       buildPassbookLaunch + rents
           passbook.ts     buildOpenPassbook / buildClosePassbook
           streamflow.ts   verifyStream (optional peer, lazy)
           audit.ts        auditDeployment trust report
docs/      architecture and design notes
```

## Status

Version 0.1.0. Honest state of verification:

- **Green:** host unit tests (program + SDK), including byte-for-byte
  round-trips of every proxied instruction through the pinned upstream
  decoder, and the TS/Rust layout parity suite.
- **Not yet:** an SBF build + devnet deployment with an end-to-end
  integration run (launch, stream, sweep, open, burn-to-close), and an
  external review. The upstream engine is formally verified; THIS wrapper is
  not audited. Do not put mainnet value behind it yet.

Built on [Percolator](https://github.com/anza-xyz/percolator) by
[@toly](https://x.com/aeyakovenko), through
[OpenPerps OSS](https://github.com/itsbenjiidunn/openperps-oss), pinned at a
reviewed revision. Passbook deliberately adds no risk logic on top of them:
it only decides who holds the keys. The answer is: a program, and you.

## License

Apache-2.0.
