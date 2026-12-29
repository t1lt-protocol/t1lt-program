use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, Mint, TokenAccount, TokenInterface, TransferChecked};

/// Moves tokens and does nothing for zero.
pub fn send<'info>(
    program: &Interface<'info, TokenInterface>,
    mint: &InterfaceAccount<'info, Mint>,
    from: &InterfaceAccount<'info, TokenAccount>,
    to: &InterfaceAccount<'info, TokenAccount>,
    authority: AccountInfo<'info>,
    amount: u64,
    signer: Option<&[&[u8]]>,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    let accounts = TransferChecked {
        from: from.to_account_info(),
        mint: mint.to_account_info(),
        to: to.to_account_info(),
        authority,
    };
    match signer {
        Some(seeds) => token_interface::transfer_checked(
            CpiContext::new_with_signer(program.key(), accounts, &[seeds]),
            amount,
            mint.decimals,
        ),
        None => token_interface::transfer_checked(CpiContext::new(program.key(), accounts), amount, mint.decimals),
    }
}
