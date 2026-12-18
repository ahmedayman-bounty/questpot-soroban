# questpot on Stellar

Escrowed bounty pots, as a Soroban contract. Bounty money sits in the contract,
not in a promise.

This is the Stellar port of the Gno realm at
[github.com/bugshunter666/questpot](https://github.com/bugshunter666/questpot).
The design and the invariants are the same; the places it had to differ are
called out below.

A poster opens a pot with a title, a reward per accepted finding and a deadline,
and escrows the money in the contract. Anyone can submit a finding by publishing
a hash of their write-up plus a URI where it can be read. The poster accepts
findings one at a time and the contract pays the hunter straight out of the
escrow. Whatever is left when the poster closes the pot goes back to the poster.

## Live on testnet

- Contract: `CDZLX4MXIDEYSNRP6BK5WL6IFGWJ7NFH5FMGXMHRYXW5L3AYFJYWKQ5M`
- Token: native XLM, through its Stellar Asset Contract
  `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`
- Explorer: https://stellar.expert/explorer/testnet/contract/CDZLX4MXIDEYSNRP6BK5WL6IFGWJ7NFH5FMGXMHRYXW5L3AYFJYWKQ5M

Real transactions, in order: a pot opened with 5 XLM escrowed, a finding
submitted, that finding paid 1 XLM to the hunter, then a second pot opened and
closed with its whole 3 XLM refunded. Every hash is in [DEPLOY.md](DEPLOY.md).

After that run pot 1 holds 4 XLM of escrow (5 escrowed minus 1 paid) and pot 2
holds nothing, which is the per-pot accounting working on chain rather than in a
test.

## What the contract enforces

The part that matters is that **pots never share money**. The contract's token
balance is the sum of every pot's budget, and a contract that trusted its own
balance would let a second pot spend the first pot's coins. So:

- every payout is checked against that pot's own `budget` and decremented in the
  same call, so a pot that runs dry cannot reach another pot's escrow;
- `close` refunds only what is left of that pot's own budget;
- the reward cannot be larger than the escrow, the escrow must be positive, the
  title cannot be empty, and the deadline must be in the future;
- a finding can be paid exactly once;
- only the poster can accept or close;
- after the deadline no new findings arrive, but a finding that arrived before it
  can still be paid, and the poster can still close and get the remainder back.

## How this differs from the Gno realm

Two differences are forced by the platform, and one is a choice.

1. **Escrow is an explicit transfer.** The realm took the coins from the
   transaction envelope (`unsafe.OriginSend`). Here `open` takes an `escrow`
   amount and calls `transfer` on the token inside the same call. The transfer
   either lands or the whole call fails, so there is no envelope to distrust.
2. **The direct-call guard becomes `require_auth`.** The realm rejected anything
   that was not a direct user call, because an intermediate realm could attach
   coins and spend them somewhere else. On Stellar the escrow is pulled from the
   poster's account by the contract itself, and `poster.require_auth()` is what
   makes it the poster's own money, so the attack the guard existed for has no
   equivalent here.
3. **Storage is explicit.** Pots and findings are persistent ledger entries, and
   each write extends their TTL to about thirty days. That is enough for a
   bounty that runs for weeks; a pot nobody touches for longer than that would
   need its entries bumped again before it can be read or paid.

## Layout

```
contracts/questpot/src/lib.rs    the contract
contracts/questpot/src/test.rs   12 tests over the escrow and payout rules
DEPLOY.md                        every command and transaction hash
```

## How to run

Requires Rust and stellar-cli v30 or newer.

```bash
cargo test                                   # 12 tests, no network
stellar contract build                       # target/wasm32v1-none/release/questpot.wasm
```

Deploy and use it on testnet:

```bash
stellar keys generate me --network testnet --fund
stellar contract id asset --asset native --network testnet
stellar contract deploy \
  --wasm target/wasm32v1-none/release/questpot.wasm \
  --source me --network testnet \
  -- --token CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC
```

Open a pot with 5 XLM escrowed and a 1 XLM reward per accepted finding:

```bash
stellar contract invoke --id <CONTRACT_ID> --source me --network testnet -- \
  open --poster <YOUR_ADDRESS> --title "tavern review" \
  --reward 10000000 --deadline 1798488000 --escrow 50000000
```

Amounts are in stroops: 10,000,000 is 1 XLM. `--deadline` is unix seconds.

Submit a finding, then accept it as the poster:

```bash
stellar contract invoke --id <CONTRACT_ID> --source hunter --network testnet -- \
  submit --hunter <HUNTER_ADDRESS> --id 1 \
  --uri "https://example.org/reports/tavern.md" --hash "sha256:9f2b7c41"

stellar contract invoke --id <CONTRACT_ID> --source me --network testnet -- \
  accept --poster <YOUR_ADDRESS> --id 1 --index 0
```

Close a pot and get the remainder back:

```bash
stellar contract invoke --id <CONTRACT_ID> --source me --network testnet -- \
  close --poster <YOUR_ADDRESS> --id 1
```

Read only views: `token`, `pots_count`, `pot`, `findings_count`, `finding`,
`budget`, `paid`, `is_accepted`, `hunter`. `pot` returns the whole pot, so a
client can render the list from `pots_count` plus one `pot` call per id.

## The app

The page at https://ahmedayman-bounty.github.io/questpot-soroban/ reads this
contract over Soroban RPC. It calls the read only views (`pots_count`, `pot`,
`finding`) through `simulateTransaction`, which never signs and never sends, and
renders what the chain returns. If Soroban RPC cannot be reached it shows the
state it last read and labels it as a snapshot. The source is `index.html` in
this repo; the Stellar SDK it uses is loaded from jsDelivr, pinned to v13.

## What is finished, and what is not

Finished: the contract, the fourteen tests, the testnet deployment, a real
open / submit / accept / close run with the transaction hashes to check, and the
page that reads it live.

Not finished, and worth saying plainly:

- No demo video of this contract yet. The one on the older DoraHacks build is of
  the Gno realm, not this one.
- No audit. The escrow logic is small enough to read in one sitting and the tests
  cover the rules above, but nothing here has been reviewed by anyone else.
- Findings are stored on chain as strings, so a pot with hundreds of findings
  would get expensive to read one by one. There is no pagination and no index.
- There is no admin, no pause and no upgrade path. That is deliberate: the
  contract holds money and nothing in it can move a pot's escrow except its own
  poster accepting a finding or closing the pot.

## Licence

MIT.
