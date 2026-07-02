/// Open / close builders for passbook positions. Pure (no network).
///
/// Opening produces one transaction: create + initialize the 1-of-1 NFT mint,
/// prepare the token accounts, pre-fund the position PDA, then the program
/// instruction that mints the passbook, opens the PDA-owned portfolio,
/// deposits, and places the order.
///
/// Closing is burn-to-close: the program flattens, settles, withdraws to the
/// holder, and burns the passbook. Flatten parameters are caller-supplied and
/// ENGINE-verified: if they do not fully close the position, the withdraw
/// refuses (open legs) and the whole transaction reverts, so a wrong client
/// can never lose the position, only fail to close it.

import { PublicKey, SystemProgram, type TransactionInstruction, type Connection } from "@solana/web3.js";
import { portfolioPda, portfolioAccountSize, houseCapPda, feeConfigPda, riskConfigPda, housePortfolioPda, VAULT_SEED } from "@opp-oss/sdk";

import { passbookPda, ata, MINT_SIZE, TOKEN_PROGRAM_ID } from "./pda.js";
import { openPassbookIx, closePassbookIx } from "./instructions.js";
import { createAtaIdempotentIx } from "./launch.js";

export const SIDE_LONG = 0;
export const SIDE_SHORT = 1;

/// Rent lamports an open needs. Fetch once, reuse for every open.
export interface OpenRents {
  nftMint: bigint;
  portfolio: bigint;
}

export async function fetchOpenRents(connection: Connection): Promise<OpenRents> {
  const [nftMint, portfolio] = await Promise.all([
    connection.getMinimumBalanceForRentExemption(MINT_SIZE),
    connection.getMinimumBalanceForRentExemption(portfolioAccountSize(1)),
  ]);
  return { nftMint: BigInt(nftMint), portfolio: BigInt(portfolio) };
}

export interface OpenPassbookInput {
  passbookProgram: PublicKey;
  openperpsProgram: PublicKey;
  launch: PublicKey;
  market: PublicKey;
  /// The launch token (collateral of the coin-margin market).
  mint: PublicKey;
  /// Fresh keypair public key for the passbook NFT (caller signs with it).
  nftMint: PublicKey;
  holder: PublicKey;
  /// The holder's token account holding the collateral to deposit.
  holderToken: PublicKey;
  side: number;
  assetIndex: number;
  sizeQ: bigint;
  execPrice: bigint;
  feeBps: bigint;
  depositAmount: bigint;
  rents: OpenRents;
}

export interface OpenPassbook {
  position: PublicKey;
  portfolio: PublicKey;
  holderNftAccount: PublicKey;
  positionToken: PublicKey;
  /// One transaction, in order. Sign with the holder AND the nftMint keypair.
  instructions: TransactionInstruction[];
}

/// SPL `InitializeMint2(decimals=0, mintAuthority=position, freeze=None)`,
/// hand-built (tag 20) to keep the dependency surface at web3.js only.
function initializeNftMintIx(nftMint: PublicKey, mintAuthority: PublicKey): TransactionInstruction {
  const data = new Uint8Array(1 + 1 + 32 + 1);
  data[0] = 20;
  data[1] = 0; // decimals: a passbook is indivisible
  data.set(mintAuthority.toBytes(), 2);
  data[34] = 0; // freeze authority: None (a freezable passbook is refused on-chain too)
  return {
    programId: TOKEN_PROGRAM_ID,
    keys: [{ pubkey: nftMint, isSigner: false, isWritable: true }],
    data: Buffer.from(data),
  } as TransactionInstruction;
}

/// SPL `Transfer` (tag 3), hand-built.
function tokenTransferIx(
  source: PublicKey,
  destination: PublicKey,
  owner: PublicKey,
  amount: bigint,
): TransactionInstruction {
  const data = new Uint8Array(1 + 8);
  data[0] = 3;
  new DataView(data.buffer).setBigUint64(1, amount, true);
  return {
    programId: TOKEN_PROGRAM_ID,
    keys: [
      { pubkey: source, isSigner: false, isWritable: true },
      { pubkey: destination, isSigner: false, isWritable: true },
      { pubkey: owner, isSigner: true, isWritable: false },
    ],
    data: Buffer.from(data),
  } as TransactionInstruction;
}

export function buildOpenPassbook(input: OpenPassbookInput): OpenPassbook {
  const [position, positionBump] = passbookPda(input.passbookProgram, input.nftMint);
  const [portfolio, portfolioBump] = portfolioPda(input.openperpsProgram, position, input.market);
  const [holderNftAccount] = ata(input.holder, input.nftMint);
  const [positionToken] = ata(position, input.mint);
  const [housePortfolio] = housePortfolioPda(input.openperpsProgram, input.market);
  const [vaultToken] = PublicKey.findProgramAddressSync(
    [VAULT_SEED, input.market.toBuffer()],
    input.openperpsProgram,
  );
  const [houseCap] = houseCapPda(input.openperpsProgram, input.market);
  const [feeConfig] = feeConfigPda(input.openperpsProgram, input.market);
  const [riskConfig] = riskConfigPda(input.openperpsProgram, input.market);

  const instructions: TransactionInstruction[] = [
    // The 1-of-1 NFT mint, authority surrendered to the position PDA.
    SystemProgram.createAccount({
      fromPubkey: input.holder,
      newAccountPubkey: input.nftMint,
      lamports: Number(input.rents.nftMint),
      space: MINT_SIZE,
      programId: TOKEN_PROGRAM_ID,
    }),
    initializeNftMintIx(input.nftMint, position),
    // Where the passbook lands and where the collateral stages.
    createAtaIdempotentIx({
      payer: input.holder,
      ataAddress: holderNftAccount,
      owner: input.holder,
      mint: input.nftMint,
    }),
    createAtaIdempotentIx({
      payer: input.holder,
      ataAddress: positionToken,
      owner: position,
      mint: input.mint,
    }),
    // Stage the collateral under the position PDA and pre-fund the PDA with
    // the portfolio rent it pays inside the program instruction.
    tokenTransferIx(input.holderToken, positionToken, input.holder, input.depositAmount),
    SystemProgram.transfer({
      fromPubkey: input.holder,
      toPubkey: position,
      lamports: Number(input.rents.portfolio),
    }),
    // Mint the passbook, open the portfolio, deposit, place the order.
    openPassbookIx({
      passbookProgram: input.passbookProgram,
      launch: input.launch,
      market: input.market,
      housePortfolio,
      portfolio,
      position,
      nftMint: input.nftMint,
      holder: input.holder,
      holderNftAccount,
      positionToken,
      vaultToken,
      openperpsProgram: input.openperpsProgram,
      houseCap,
      feeConfig,
      riskConfig,
      side: input.side,
      assetIndex: input.assetIndex,
      sizeQ: input.sizeQ,
      execPrice: input.execPrice,
      feeBps: input.feeBps,
      depositAmount: input.depositAmount,
      positionBump,
      portfolioBump,
    }),
  ];

  return { position, portfolio, holderNftAccount, positionToken, instructions };
}

export interface ClosePassbookInput {
  passbookProgram: PublicKey;
  openperpsProgram: PublicKey;
  launch: PublicKey;
  market: PublicKey;
  mint: PublicKey;
  nftMint: PublicKey;
  holder: PublicKey;
  /// Destination for principal plus PnL. Created idempotently when
  /// `createHolderToken` is true.
  holderToken: PublicKey;
  createHolderToken?: boolean;
  /// Flatten leg: the exact opposite of the open (engine-verified; a partial
  /// flatten makes the withdraw, and therefore the whole close, revert).
  /// `sizeQ` 0 skips the flatten (already flat, e.g. liquidated).
  side: number;
  assetIndex: number;
  sizeQ: bigint;
  execPrice: bigint;
  feeBps: bigint;
  /// Full withdrawable capital after settle. 0 skips the payout.
  withdrawAmount: bigint;
}

export function buildClosePassbook(input: ClosePassbookInput): TransactionInstruction[] {
  const [position, positionBump] = passbookPda(input.passbookProgram, input.nftMint);
  const [portfolio] = portfolioPda(input.openperpsProgram, position, input.market);
  const [holderNftAccount] = ata(input.holder, input.nftMint);
  const [housePortfolio] = housePortfolioPda(input.openperpsProgram, input.market);
  const [vaultToken] = PublicKey.findProgramAddressSync(
    [VAULT_SEED, input.market.toBuffer()],
    input.openperpsProgram,
  );
  const [houseCap] = houseCapPda(input.openperpsProgram, input.market);
  const [feeConfig] = feeConfigPda(input.openperpsProgram, input.market);
  const [riskConfig] = riskConfigPda(input.openperpsProgram, input.market);

  const instructions: TransactionInstruction[] = [];
  if (input.createHolderToken) {
    instructions.push(
      createAtaIdempotentIx({
        payer: input.holder,
        ataAddress: input.holderToken,
        owner: input.holder,
        mint: input.mint,
      }),
    );
  }
  instructions.push(
    closePassbookIx({
      passbookProgram: input.passbookProgram,
      launch: input.launch,
      market: input.market,
      housePortfolio,
      portfolio,
      position,
      nftMint: input.nftMint,
      holder: input.holder,
      holderNftAccount,
      vaultToken,
      holderToken: input.holderToken,
      openperpsProgram: input.openperpsProgram,
      houseCap,
      feeConfig,
      riskConfig,
      side: input.side,
      assetIndex: input.assetIndex,
      sizeQ: input.sizeQ,
      execPrice: input.execPrice,
      feeBps: input.feeBps,
      withdrawAmount: input.withdrawAmount,
      positionBump,
    }),
  );
  return instructions;
}
