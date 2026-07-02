/// PDA derivations for the Passbook program. Two seeds run the whole system:
/// `[b"launch", market]` (the launch state AND the OpenPerps market authority)
/// and `[b"passbook", nft_mint]` (a position owner). Everything else derives
/// from the OpenPerps program via @opp-oss/sdk.

import { PublicKey } from "@solana/web3.js";

export const LAUNCH_SEED = new TextEncoder().encode("launch");
export const PASSBOOK_SEED = new TextEncoder().encode("passbook");

/** SPL Token program (v1). */
export const TOKEN_PROGRAM_ID = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
/** SPL Associated Token Account program. */
export const ATA_PROGRAM_ID = new PublicKey("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
/** SPL Mint account size (for creating the passbook NFT mint). */
export const MINT_SIZE = 82;

/** The per-market launch PDA: the launch record AND the market authority. */
export function launchPda(
  passbookProgram: PublicKey,
  market: PublicKey,
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [LAUNCH_SEED, market.toBuffer()],
    passbookProgram,
  );
}

/** A position owner PDA, keyed solely by its passbook NFT mint. */
export function passbookPda(
  passbookProgram: PublicKey,
  nftMint: PublicKey,
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [PASSBOOK_SEED, nftMint.toBuffer()],
    passbookProgram,
  );
}

/** Associated token account of `owner` for `mint` (used for the launch escrow
 *  and the position collateral account). Returns `[address, bump]` because the
 *  on-chain program re-derives with the bump. */
export function ata(owner: PublicKey, mint: PublicKey): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [owner.toBuffer(), TOKEN_PROGRAM_ID.toBuffer(), mint.toBuffer()],
    ATA_PROGRAM_ID,
  );
}

/** The launch escrow: ATA(launch PDA, mint). This is the exact address an
 *  external lock platform streams into when its recipient is the launch PDA. */
export function escrowAta(launch: PublicKey, mint: PublicKey): [PublicKey, number] {
  return ata(launch, mint);
}
