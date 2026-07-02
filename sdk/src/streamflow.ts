/// Streamflow verification: prove that a launch's liquidity really is
/// streaming from an external lock, to the right escrow, on a schedule the
/// creator cannot cancel. This is the credibility half of the launch story;
/// the lock lives on a neutral, established platform where anyone can inspect
/// it, and this module ties that stream to the on-chain launch record.
///
/// `@streamflow/stream` is an OPTIONAL peer dependency, imported lazily, so
/// the SDK stays dependency-light for integrators who do not verify streams.

import type { Connection, PublicKey } from "@solana/web3.js";

export interface StreamCheck {
  ok: boolean;
  detail: string;
}

export interface StreamReport {
  ok: boolean;
  checks: Record<string, StreamCheck>;
}

export interface VerifyStreamInput {
  connection: Connection;
  /// The Streamflow stream id (its account address).
  streamId: string;
  /// The launch PDA the stream must pay to.
  expectedRecipient: PublicKey;
  /// The launch mint the stream must vest.
  expectedMint: PublicKey;
}

/// Verify a Streamflow stream against a launch. Returns a structured report
/// (never throws on a failed check; throws only when the optional
/// `@streamflow/stream` peer is not installed or the stream cannot be read).
export async function verifyStream(input: VerifyStreamInput): Promise<StreamReport> {
  let StreamflowSolana: any;
  try {
    // Non-literal specifier: the optional peer is resolved at runtime only,
    // so integrators who never verify streams do not need it installed.
    const specifier = "@streamflow/stream";
    StreamflowSolana = ((await import(specifier)) as any).StreamflowSolana;
  } catch {
    throw new Error(
      "verifyStream needs the optional peer dependency @streamflow/stream (npm i @streamflow/stream).",
    );
  }
  const client = new StreamflowSolana.SolanaStreamClient(input.connection.rpcEndpoint);
  const stream: any = await client.getOne({ id: input.streamId });

  const checks: Record<string, StreamCheck> = {};
  const recipient = String(stream.recipient);
  checks.recipient = {
    ok: recipient === input.expectedRecipient.toBase58(),
    detail: `stream pays ${recipient}; launch escrow owner is ${input.expectedRecipient.toBase58()}`,
  };
  const mint = String(stream.mint);
  checks.mint = {
    ok: mint === input.expectedMint.toBase58(),
    detail: `stream vests ${mint}; launch mint is ${input.expectedMint.toBase58()}`,
  };
  checks.cancelable = {
    ok: stream.cancelableBySender === false,
    detail: stream.cancelableBySender
      ? "SENDER CAN CANCEL the stream: the creator can stop the liquidity at will"
      : "the sender cannot cancel: the schedule is committed",
  };
  checks.notClosed = {
    ok: !stream.closed && Number(stream.canceledAt ?? 0) === 0,
    detail: stream.closed || Number(stream.canceledAt ?? 0) !== 0 ? "stream is closed or canceled" : "stream is live",
  };

  return { ok: Object.values(checks).every((c) => c.ok), checks };
}
