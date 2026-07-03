/// PDA derivations for the Position program. Two seeds run the whole system:
/// `[b"launch", market]` (the launch state AND the OpenPerps market authority)
/// and `[b"position", nft_mint]` (a position owner). Everything else derives
/// from the OpenPerps program via @opp-oss/sdk.

import { PublicKey } from "@solana/web3.js";

export const LAUNCH_SEED = new TextEncoder().encode("launch");
export const STATE_SEED = new TextEncoder().encode("state");
export const POSITION_SEED = new TextEncoder().encode("position");

/** SPL Token program (v1); the collateral side. */
export const TOKEN_PROGRAM_ID = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
/** SPL Token-2022 program; position NFTs live here so their metadata sits
 *  inside the mint account (no URI hosting) and the mint is closeable at burn
 *  (all rent returns to the holder). */
export const TOKEN_2022_PROGRAM_ID = new PublicKey("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
/** SPL Associated Token Account program. */
export const ATA_PROGRAM_ID = new PublicKey("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
/** Allocated size of a position NFT mint: base(165) + account-type(1) +
 *  MintCloseAuthority TLV(36) + MetadataPointer TLV(68). */
export const POSITION_MINT_SPACE = 270;
/** Rent budget (bytes) for the mint INCLUDING the Token-2022 metadata
 *  reallocation (TLV header + update authority + mint + name/symbol/uri). */
export const POSITION_MINT_RENT_SPACE = 460;

/** The per-market launch AUTHORITY PDA: the OpenPerps market authority and
 *  the escrow owner. Data-free by design (the upstream program pays rent out
 *  of it via System transfers, which refuse a data-carrying source). Point a
 *  lock platform's stream recipient at THIS address. */
export function launchPda(
  positionProgram: PublicKey,
  market: PublicKey,
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [LAUNCH_SEED, market.toBuffer()],
    positionProgram,
  );
}

/** The per-market launch STATE PDA: the immutable launch record. */
export function launchStatePda(
  positionProgram: PublicKey,
  market: PublicKey,
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [STATE_SEED, market.toBuffer()],
    positionProgram,
  );
}

/** A position owner PDA, keyed solely by its position NFT mint. */
export function positionPda(
  positionProgram: PublicKey,
  nftMint: PublicKey,
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [POSITION_SEED, nftMint.toBuffer()],
    positionProgram,
  );
}

/** Associated token account of `owner` for `mint`. The token program is part
 *  of the ATA derivation, so Token-2022 accounts pass it explicitly. Returns
 *  `[address, bump]` because the on-chain program re-derives with the bump. */
export function ata(
  owner: PublicKey,
  mint: PublicKey,
  tokenProgram: PublicKey = TOKEN_PROGRAM_ID,
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [owner.toBuffer(), tokenProgram.toBuffer(), mint.toBuffer()],
    ATA_PROGRAM_ID,
  );
}

/** The launch escrow: ATA(launch PDA, mint). This is the exact address an
 *  external lock platform streams into when its recipient is the launch PDA. */
export function escrowAta(launch: PublicKey, mint: PublicKey): [PublicKey, number] {
  return ata(launch, mint);
}
