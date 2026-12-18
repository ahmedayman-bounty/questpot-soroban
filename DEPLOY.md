# Deployment on Stellar testnet

Every command below was run in this order on 18 December 2026 against the
Stellar testnet. The contract is live; the hashes are the proof.

## Addresses

| What | Value |
| --- | --- |
| Contract | `CDZLX4MXIDEYSNRP6BK5WL6IFGWJ7NFH5FMGXMHRYXW5L3AYFJYWKQ5M` |
| Token (native XLM SAC) | `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC` |
| Poster | `GAAYWJWUNQALOLTVMGYPUQSHNYKWZLZQ2AINN2KWGDPH4TNRLBUJL3QT` |
| Hunter | `GA43F2FYUCPC7ITK2RQ6NBUMVYIC2P2YGETI7HPSUATTCL6O6UPMIAEY` |

Both accounts were created and funded by friendbot on testnet. They are testnet
identities only. No secret key, seed phrase or identity file is in this repo.

## Build

```bash
cargo test
stellar contract build
```

14 tests pass. The build produces
`target/wasm32v1-none/release/questpot.wasm` (29,169 bytes).

## Deploy

```bash
stellar keys generate questpot-deployer --network testnet --fund
stellar contract id asset --asset native --network testnet
stellar contract deploy \
  --wasm target/wasm32v1-none/release/questpot.wasm \
  --source questpot-deployer --network testnet \
  -- --token CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC
```

- deploy: `50dc52be11552e2fb97c8e8106bc05c1d306f696dbcec7d5000e2b3b38fc35c9`
  https://stellar.expert/explorer/testnet/tx/50dc52be11552e2fb97c8e8106bc05c1d306f696dbcec7d5000e2b3b38fc35c9

## The run

### Pot 1: opened with 5 XLM escrowed

```bash
stellar contract invoke --id $ID --source questpot-deployer --network testnet -- \
  open --poster $POSTER --title "tavern review" \
  --reward 10000000 --deadline 1798488000 --escrow 50000000
```

- returns `1`
- tx: `fca8d36333ff0466d7744740003b6111da8a52ed0af716b2f969c345e1ed5ed9`
  https://stellar.expert/explorer/testnet/tx/fca8d36333ff0466d7744740003b6111da8a52ed0af716b2f969c345e1ed5ed9
- the native token contract emitted `transfer` from the poster to the contract
  for `50000000` stroops, so the escrow is on chain, not just in contract state

### Pot 1: a finding submitted by the hunter

```bash
stellar contract invoke --id $ID --source questpot-hunter --network testnet -- \
  submit --hunter $HUNTER --id 1 \
  --uri "https://example.org/reports/tavern.md" --hash "sha256:9f2b7c41"
```

- returns `0`, the finding index
- tx: `327f2b32e7d8ae73b9e210897be15fda56e81a489b8fd49aa94fcce99eb68dcb`
  https://stellar.expert/explorer/testnet/tx/327f2b32e7d8ae73b9e210897be15fda56e81a489b8fd49aa94fcce99eb68dcb

### Pot 1: the poster accepts it, 1 XLM paid

```bash
stellar contract invoke --id $ID --source questpot-deployer --network testnet -- \
  accept --poster $POSTER --id 1 --index 0
```

- tx: `57c19d386c415831a46716e93c41118bd9f9923cdd5dd01c2b5217d841306276`
  https://stellar.expert/explorer/testnet/tx/57c19d386c415831a46716e93c41118bd9f9923cdd5dd01c2b5217d841306276
- the token emitted `transfer` from the contract to the hunter for `10000000`
  stroops

State after the payout, read back from the chain:

```json
{"budget":"40000000","deadline":1798488000,"findings":1,"id":1,"paid":"10000000","poster":"GAAYWJWUNQALOLTVMGYPUQSHNYKWZLZQ2AINN2KWGDPH4TNRLBUJL3QT","reward":"10000000","status":0,"title":"tavern review"}
```

The hunter's native balance on Horizon went from 10,000 XLM (friendbot) to
10,000.98 XLM: minus the submit fee, plus the 1 XLM reward.

### Pot 2: opened with 3 XLM, then closed and fully refunded

```bash
stellar contract invoke --id $ID --source questpot-deployer --network testnet -- \
  open --poster $POSTER --title "second pot, will be closed" \
  --reward 20000000 --deadline 1798488000 --escrow 30000000

stellar contract invoke --id $ID --source questpot-deployer --network testnet -- \
  close --poster $POSTER --id 2
```

- open tx: `2fc2bb0d8d289e10dff863913401b3846d0f598c3d446b3ecb13013f3af10dc6`
  https://stellar.expert/explorer/testnet/tx/2fc2bb0d8d289e10dff863913401b3846d0f598c3d446b3ecb13013f3af10dc6
- close tx: `9089b5a3d02be950b6dd7c0192ddb19ca8d18c29fe3b1cb346ef6d0b680486a3`
  https://stellar.expert/explorer/testnet/tx/9089b5a3d02be950b6dd7c0192ddb19ca8d18c29fe3b1cb346ef6d0b680486a3
- `close` returned `30000000` and the token emitted a `transfer` of all 3 XLM
  back to the poster, so closing refunds the remainder and nothing else

## What this proves, and what it does not

It proves the contract deploys, that escrow really moves into it, that a payout
really reaches a hunter, and that closing refunds the remainder, all on testnet
with hashes to check.

The contract was redeployed on 18 December with two storage-lifetime fixes: the
instance entry is now bumped at the start of every state-changing call, submit
included, and a pot's entries are extended to its own deadline (with the deadline
capped at 180 days, the most the host allows) instead of a flat thirty days. A
pot that sits quiet for months now still works, and `submit` no longer depends on
someone else having called `open` recently.

It does not prove the contract is safe against every adversarial case. The
tests cover the rules the contract is built around, including that one pot cannot
spend another pot's escrow, but nothing here has been audited.
