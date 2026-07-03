# Deployment runbook

How to stand a deployment up, and how to make its guarantees irreversible.
The order matters: every step below reduces what the deployer can do, and the
trust report (`opp-position audit`) turns green as each one lands.

## The two deployment models

Both are first-class; they answer different needs and coexist.

**Model A, the canonical shared deployment.** One instance, deployed once,
that every builder and user creates markets on (the programs are multi-market
with no global admin surface, so sharing costs nothing). Its upgrade
authority is handed to a widely trusted custodian through the consented
ceremony below (for this stack the natural candidate is Percolator's author),
with a pre-announced burn as the fallback. This is the Schelling point:
one address everyone integrates, one authority everyone can see.

**Model B, the sovereign deployment.** A builder who wants zero dependence on
anyone deploys their own instance with `scripts/deploy-sovereign.sh`, which
deploys and **burns the upgrade authority in the same run** and refuses to
succeed otherwise. The instance is born ownerless: nobody, including its own
deployer, can ever upgrade or close it. Verified live on devnet: instance
`5BdcHdS2WLxbWCXPgc39JX76H7djGcXFMPiWUdk5f8ta` (Authority: none) passed the
full end-to-end suite, open through burn-to-close with payout, AFTER the burn.

The audit's `fullyRenounced` check aggregates what either model must
eventually reach for a market to be beyond anyone's power: both programs
immutable, the liquidity seed committed forever, and a verifiable oracle.

## 1. Build and deploy

```
# build (WSL / Linux, Agave toolchain)
cargo-build-sbf --manifest-path program/Cargo.toml

# deploy (any funded keypair; keep the program keypair offline afterward)
solana program deploy target/deploy/openperps_position.so \
  --program-id target/deploy/openperps_position-keypair.json \
  --keypair <payer.json> --url <cluster>
```

Deploy (or reuse) an OpenPerps program the same way; the position program
binds to whichever OpenPerps deployment each launch records.

## 2. Decide who holds the upgrade authority

On Solana the "owner" of an upgradeable program is its **upgrade authority**.
It is a transferable capability:

```
# hand it to another wallet or a multisig (e.g. Squads)
solana program set-upgrade-authority <PROGRAM_ID> \
  --new-upgrade-authority <PUBKEY> --upgrade-authority <current.json>

# or burn it: the program becomes immutable, permanently
solana program set-upgrade-authority <PROGRAM_ID> \
  --upgrade-authority <current.json> --final
```

Know exactly what the authority can do. It can upgrade the program to
arbitrary code, and it can `solana program close <PROGRAM_ID>`, which makes
the program non-executable. Closing does NOT let anyone take user funds, but
it strands them: vault tokens sit behind PDA signatures that no longer
execute. So the goal "the deployer can walk away but can never take or block
user money" has exactly one configuration:

| Upgrade authority | Deployer can steal | Deployer can brick withdrawals |
|---|---|---|
| deployer wallet | yes (upgrade to hostile code) | yes (upgrade or close) |
| multisig / timelock | only with the quorum | only with the quorum |
| **burned (`--final`)** | **no** | **no** |

Burn both programs' authorities for a production deployment. The audit's
first two checks (`positionFrozen`, `openperpsFrozen`) verify exactly this,
so integrators can see it rather than take anyone's word.

### The handover ceremony (custody by a public figure)

Handing the authority to a widely trusted person (for this stack, the
natural candidate is Percolator's author) is a legitimate alternative to an
immediate burn, IF it is done as a consented, verifiable ceremony and never
as a blind transfer:

1. NEVER send the authority to an unverified address. A transfer is one-way;
   a guessed or squatted address is worse than keeping the key.
2. Use the checked path, where the RECEIVING key must co-sign
   (`SetAuthorityChecked`; recent CLIs default to requiring the new
   authority's signature). The acceptance signature is the on-chain receipt.
3. Announce the full script up front, with a deadline: the authority goes to
   the named person, or it is burned. No branch keeps it with the deployer.
4. On acceptance, publish the transaction; the audit thereafter reports the
   custodian's address as `upgradeAuthority`, verifiable by anyone. On a
   missed deadline, burn as promised.

Custody by a person is still one key (it can be lost, stolen, or pressured);
the audit keeps reporting it as non-frozen, which is accurate. The end state
for maximum trustlessness remains the burn, whoever performs it.

## 3. Launch checklist

1. `buildPositionLaunch` with `reclaimSlot: 0n` for a permanently committed
   seed (any other value is shown verbatim by the audit).
2. Create the vesting stream on the lock platform with **recipient = the
   launch authority PDA** and cancellation disabled. `verifyStream` flags a
   sender-cancelable stream.
3. Anyone runs `opp-position sweep <market>` on whatever schedule they like;
   liquidity depth tracks the unlock schedule and nothing else.
4. Once a real pool exists, graduate the oracle (`ProxySetDexPool`, a one-way
   ratchet upstream) so the mark comes from on-chain reserves and the relayer
   key stops mattering.

## 4. The exit story requires nothing from you

Positions are Token-2022 NFTs in holder wallets; `opp-position close` (or any
client built on the SDK) flattens, settles, pays out, burns, and reclaims all
rent against nothing but the two programs. Publish the program ids; that is
the entire operational dependency surface of an exit.
