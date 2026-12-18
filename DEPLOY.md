# Deployment on Stellar testnet

Every command below was run in this order on 18 December 2026 against the
Stellar testnet. The contract is live; the hashes are the proof.

## Addresses

| What | Value |
| --- | --- |
| Contract | `CCNPRGFE6VR7UNXIIACEQN5HODNJQVHSJ7QTX2ZQG5JV5H5KPXSVY6SM` |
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

12 tests pass. The build produces
`target/wasm32v1-none/release/questpot.wasm` (28,859 bytes).

## Deploy

```bash
stellar keys generate questpot-deployer --network testnet --fund
stellar contract id asset --asset native --network testnet
stellar contract deploy \
  --wasm target/wasm32v1-none/release/questpot.wasm \
  --source questpot-deployer --network testnet \
  -- --token CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC
```

- deploy: `4eebe67bd3faa9d36a2694d5ebbec5a923f89e049c090695d02020376c621069`
  https://stellar.expert/explorer/testnet/tx/4eebe67bd3faa9d36a2694d5ebbec5a923f89e049c090695d02020376c621069

## The run

### Pot 1: opened with 5 XLM escrowed

```bash
stellar contract invoke --id $ID --source questpot-deployer --network testnet -- \
  open --poster $POSTER --title "tavern review" \
  --reward 10000000 --deadline 1798488000 --escrow 50000000
```

- returns `1`
- tx: `e107e2870e5f430b305db1ea4dfbd2b9ec23e9cf1b27f41be7ae5ca012bf67f9`
  https://stellar.expert/explorer/testnet/tx/e107e2870e5f430b305db1ea4dfbd2b9ec23e9cf1b27f41be7ae5ca012bf67f9
- the native token contract emitted `transfer` from the poster to the contract
  for `50000000` stroops, so the escrow is on chain, not just in contract state

### Pot 1: a finding submitted by the hunter

```bash
stellar contract invoke --id $ID --source questpot-hunter --network testnet -- \
  submit --hunter $HUNTER --id 1 \
  --uri "https://example.org/reports/tavern.md" --hash "sha256:9f2b7c41"
```

- returns `0`, the finding index
- tx: `5037d5a96e293d7f679c8184c22d07e4dadd9eddc3d697fb40b5cd5f52f666df`
  https://stellar.expert/explorer/testnet/tx/5037d5a96e293d7f679c8184c22d07e4dadd9eddc3d697fb40b5cd5f52f666df

### Pot 1: the poster accepts it, 1 XLM paid

```bash
stellar contract invoke --id $ID --source questpot-deployer --network testnet -- \
  accept --poster $POSTER --id 1 --index 0
```

- tx: `0943d6464b7aad6030348b6f5b23027fe18880dd302a8c462595a3813440ffcb`
  https://stellar.expert/explorer/testnet/tx/0943d6464b7aad6030348b6f5b23027fe18880dd302a8c462595a3813440ffcb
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

- open tx: `798358fcdc26671045dcc1c5e9eda16686da245a77711d4c851431a67b400007`
  https://stellar.expert/explorer/testnet/tx/798358fcdc26671045dcc1c5e9eda16686da245a77711d4c851431a67b400007
- close tx: `1c365abac3a3aad1eb0666db6095556a41a07e3f01b1146100b2bdde8f0d11db`
  https://stellar.expert/explorer/testnet/tx/1c365abac3a3aad1eb0666db6095556a41a07e3f01b1146100b2bdde8f0d11db
- `close` returned `30000000` and the token emitted a `transfer` of all 3 XLM
  back to the poster, so closing refunds the remainder and nothing else

## What this proves, and what it does not

It proves the contract deploys, that escrow really moves into it, that a payout
really reaches a hunter, and that closing refunds the remainder, all on testnet
with hashes to check.

It does not prove the contract is safe against every adversarial case. The
tests cover the rules the contract is built around, including that one pot cannot
spend another pot's escrow, but nothing here has been audited.
