#!/usr/bin/env bash
# Sovereign deployment: deploy a program and IMMEDIATELY burn its upgrade
# authority, in one script, with verification. This is Model B of the
# deployment models in docs/runbook.md: every builder can stand up their own
# instance, and the instance is born ownerless. There is no flag to keep the
# authority; if you want a custodied deployment, that is Model A and it is a
# deliberate, separate ceremony.
#
#   scripts/deploy-sovereign.sh <program.so> <payer.json> [url] [program-keypair.json]
#
# - <program.so>            the built artifact (cargo-build-sbf output)
# - <payer.json>            pays rent + fees and signs the burn
# - [url]                   cluster (default devnet)
# - [program-keypair.json]  optional pre-generated program id keypair;
#                           generated fresh (and printed) when omitted
set -euo pipefail

SO="${1:?usage: deploy-sovereign.sh <program.so> <payer.json> [url] [program-keypair.json]}"
PAYER="${2:?payer keypair required}"
URL="${3:-devnet}"
PROGRAM_KP="${4:-}"

if [ -z "$PROGRAM_KP" ]; then
  PROGRAM_KP="$(mktemp -u -t sovereign-program-XXXXXX.json)"
  solana-keygen new --no-bip39-passphrase --silent --outfile "$PROGRAM_KP"
  echo "generated program keypair: $PROGRAM_KP (discard after deploy; the id needs no key once burned)"
fi

PROGRAM_ID="$(solana-keygen pubkey "$PROGRAM_KP")"
echo "deploying $SO as $PROGRAM_ID to $URL"
solana program deploy "$SO" \
  --program-id "$PROGRAM_KP" \
  --keypair "$PAYER" \
  --url "$URL"

echo "burning the upgrade authority (irreversible)"
solana program set-upgrade-authority "$PROGRAM_ID" \
  --upgrade-authority "$PAYER" \
  --keypair "$PAYER" \
  --url "$URL" \
  --final

echo "verifying"
SHOW="$(solana program show "$PROGRAM_ID" --url "$URL")"
echo "$SHOW"
if echo "$SHOW" | grep -qi "Authority: none"; then
  echo "OK: $PROGRAM_ID is live and OWNERLESS (authority burned)."
else
  echo "ERROR: authority is not burned; inspect the program before using it." >&2
  exit 1
fi
