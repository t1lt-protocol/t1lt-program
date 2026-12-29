#!/bin/sh
# Builds the source and compares the result with the code on Solana. Reads only, needs no wallet.
#   sh scripts/verify.sh            mainnet
#   sh scripts/verify.sh devnet
set -e
cd "$(dirname "$0")/.."
PROGRAM=5MTnZhhcUHGXT4dzYWGiUSxuoU2i3W4Ug9cv3LFWDsa8
SO=target/deploy/t1lt.so
cargo build-sbf --arch v3
solana program dump -u "${1:-mainnet-beta}" "$PROGRAM" target/on-chain.so >/dev/null
# The account can be longer than the code. What comes after it has to be zeros.
SIZE=$(wc -c <"$SO")
REST=$(tail -c "+$((SIZE + 1))" target/on-chain.so | tr -d '\0' | wc -c)
hash() { if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1; }
echo "built     $(hash <"$SO")"
echo "on chain  $(head -c "$SIZE" target/on-chain.so | hash)"
if head -c "$SIZE" target/on-chain.so | cmp -s - "$SO" && [ "$REST" -eq 0 ]; then echo "The same."; else echo "Different."; exit 1; fi
