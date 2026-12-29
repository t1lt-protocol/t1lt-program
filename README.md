# T1LT program

The Solana program behind T1LT. It runs liquidity bootstrapping pools: a creator deposits tokens, the token weight of the pool falls on a schedule, and buyers trade against the pool at the weighted price until the sale closes.

This repository holds the program only. The website that uses it is not in here.

| | |
| --- | --- |
| Program, on mainnet and devnet | `5MTnZhhcUHGXT4dzYWGiUSxuoU2i3W4Ug9cv3LFWDsa8` |
| sha256 of the deployed code | `c1fe3ebcf3e659fbd32589cdbda78bf7c041542e8a6ef52129eb147d7666a988` |
| Interface | [`idl/t1lt.json`](idl/t1lt.json) |

**No outside firm has audited this program.** It can have bugs that cost you what you put in.

## Who controls it

The program can be upgraded. On mainnet that power belongs to a [Squads](https://squads.so) multisig, and two of its three members have to approve:

| | |
| --- | --- |
| Multisig | `Hw6bPPErkJKT6q965FRFdjh2hwDkuXB5cnhfckCdz7Qq` |
| Its vault, the upgrade authority | `7jbMz8hYQEsMrrzi5djcvYjVAG5gQ5FZn73tyCderS2N` |

The same vault is the admin of the settings. The admin can change the platform's part of the swap fees and the settlement delay of later sales, change which wallet those fees go to, stop or resume trading everywhere, and pause a single sale. The admin cannot stop claims. One team holds all three member keys, and there is no waiting time between approval and upgrade. An upgrade could change every rule described here.

## Check the deployed code

You need the [Solana CLI](https://solana.com/docs/intro/installation) 4.1.2. `rust-toolchain.toml` picks the Rust version.

```sh
sh scripts/verify.sh
```

It builds the source, downloads the code from mainnet and compares the two. The team got the same bytes on Linux x86-64. Another platform or CLI version may build different bytes from the same source.

## How a sale works

1. `create_sale` moves the tokens and any real collateral into vaults of the sale. The collateral is SOL or USDC. Until the start the creator can change the terms (`update_terms`) or take everything back (`cancel_sale`).
2. `buy` and `sell` trade at the weighted price. Bought tokens stay in the vault. A buyer names the version of the terms they have read, a minimum output and a deadline.
3. `settle` fixes the final split: the creator right after the close, anybody after the delay.
4. `create_dex_pool` or `join_dex_pool` puts the promised share into a Meteora DAMM v2 pool at the closing price. `lock_liquidity` locks the position until the promised date.
5. `claim` pays buyers, at once or over the vesting schedule. `pay_out` sends the creator's part, and `collect_fees` the swap fees.
6. `close_participant` and `close_sale` give the account rent back.

If no pool can be opened for 32 days after settlement, the admin and the creator can release its share together with `release_liquidity`.

Every change to a sale emits an event through a self call, with a number that has no gaps within the sale.

## What it does not protect you from

- The price can fall below what you paid. There is no minimum raise and no refund.
- Sells are paid from real collateral only and stop when it runs out.
- The creator can pause trading while the weights keep moving.
- A wallet cap counts per wallet. One person can use several wallets.
- Large trades near the close can move the closing price.

## Layout

- `programs/t1lt/src/math.rs`: weighted pool maths in fixed point, always rounded in favour of the pool
- `programs/t1lt/src/state.rs`: accounts, terms and limits
- `programs/t1lt/src/ix/`: the instructions
- `programs/t1lt/tests/vectors.txt`: 6,000 exact results that `cargo test` holds the maths against, made by `scripts/vectors.py`

Some comments mention `src/engine`. That is the pricing code of the website, which follows the same rules. The tests that run whole sales against the compiled program use that code too, so they are not in this repository.

## Report a weakness

Please do not open an issue for it. Use "Report a vulnerability" under the Security tab of this repository. Only the maintainers can read it.

## Licence

[MIT](LICENSE)
