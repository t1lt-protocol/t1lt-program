use anchor_lang::prelude::*;
use solana_sha256_hasher::hashv;

/// Leaf: sha256(0 || wallet). Node: sha256(1 || smaller || larger). The first
/// byte keeps a node from being passed off as a leaf.
pub fn verify(root: &[u8; 32], wallet: &Pubkey, proof: &[[u8; 32]]) -> bool {
    let mut node = hashv(&[&[0], wallet.as_ref()]).to_bytes();
    for side in proof {
        let (a, b) = if node <= *side { (&node, side) } else { (side, &node) };
        node = hashv(&[&[1], a, b]).to_bytes();
    }
    node == *root
}
