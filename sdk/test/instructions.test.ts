/// Byte-layout tests mirroring the Rust unit tests: the TS encoders must
/// produce exactly the payloads `program/src/instruction.rs` unpacks.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey } from "@solana/web3.js";

import {
  Tag,
  encodeInitLaunch,
  encodeOpenPosition,
  encodeClosePosition,
  encodeProxySetRiskConfig,
  encodeReclaimHouse,
  encodeSweepToHouse,
} from "../src/instructions.js";
import { launchPda, positionPda, escrowAta } from "../src/pda.js";

test("encodeInitLaunch layout", () => {
  const market = new Uint8Array(32).fill(7);
  const d = encodeInitLaunch(market, 9_999n, 255, 254, 253);
  assert.equal(d.length, 44);
  assert.equal(d[0], Tag.InitLaunch);
  assert.deepEqual(Array.from(d.subarray(1, 33)), Array.from(market));
  assert.equal(new DataView(d.buffer, d.byteOffset).getBigUint64(33, true), 9_999n);
  assert.equal(d[41], 255);
  assert.equal(d[42], 254);
  assert.equal(d[43], 253);
});

test("encodeOpenPosition layout", () => {
  const d = encodeOpenPosition({
    side: 1,
    assetIndex: 3,
    sizeQ: 1_000_000n,
    execPrice: 123n,
    feeBps: 5n,
    depositAmount: 777n,
    positionBump: 250,
    portfolioBump: 249,
  });
  assert.equal(d.length, 56);
  const dv = new DataView(d.buffer, d.byteOffset);
  assert.equal(d[0], Tag.OpenPosition);
  assert.equal(d[1], 1);
  assert.equal(dv.getUint32(2, true), 3);
  assert.equal(dv.getBigUint64(6, true), 1_000_000n);
  assert.equal(dv.getBigUint64(14, true), 0n);
  assert.equal(dv.getBigUint64(22, true), 123n);
  assert.equal(dv.getBigUint64(30, true), 5n);
  assert.equal(dv.getBigUint64(38, true), 777n);
  assert.equal(d[54], 250);
  assert.equal(d[55], 249);
});

test("encodeClosePosition layout", () => {
  const d = encodeClosePosition({
    side: 0,
    assetIndex: 0,
    sizeQ: 42n,
    execPrice: 100n,
    feeBps: 1n,
    withdrawAmount: 55n,
    positionBump: 248,
  });
  assert.equal(d.length, 55);
  assert.equal(d[0], Tag.ClosePosition);
  assert.equal(d[54], 248);
});

test("encodeProxySetRiskConfig layout", () => {
  const d = encodeProxySetRiskConfig({
    oiMultiplierBps: 50_000n,
    maxBasePositionPerWallet: 1_000n,
    maxStalenessPauseSlots: 300n,
    impactKBps: 100n,
    skewKBps: 200n,
    maxSpreadBps: 400n,
    bump: 249,
    fundLamports: 12_345n,
  });
  assert.equal(d.length, 66);
  const dv = new DataView(d.buffer, d.byteOffset);
  assert.equal(dv.getBigUint64(1, true), 50_000n);
  assert.equal(dv.getBigUint64(9, true), 1_000n);
  assert.equal(dv.getBigUint64(25, true), 300n);
  assert.equal(d[57], 249);
  assert.equal(dv.getBigUint64(58, true), 12_345n);
});

test("simple payloads", () => {
  assert.deepEqual(Array.from(encodeSweepToHouse()), [Tag.SweepToHouse]);
  const r = encodeReclaimHouse(7n);
  assert.equal(r.length, 17);
  assert.equal(r[0], Tag.ReclaimHouse);
  assert.equal(r[1], 7);
});

test("PDA derivations are canonical and stable", () => {
  const program = Keypair.generate().publicKey;
  const market = Keypair.generate().publicKey;
  const mint = Keypair.generate().publicKey;

  const [launch, launchBump] = launchPda(program, market);
  const [launch2, launchBump2] = launchPda(program, market);
  assert.ok(launch.equals(launch2));
  assert.equal(launchBump, launchBump2);
  assert.ok(!PublicKey.isOnCurve(launch.toBytes()));

  const [escrow] = escrowAta(launch, mint);
  assert.ok(!PublicKey.isOnCurve(escrow.toBytes()));

  const [position] = positionPda(program, mint);
  assert.ok(!PublicKey.isOnCurve(position.toBytes()));
  assert.ok(!position.equals(launch));
});
