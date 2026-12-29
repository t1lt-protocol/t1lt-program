use anchor_lang::prelude::*;
use anchor_spl::token::spl_token::native_mint;
use anchor_spl::token_2022::spl_token_2022::{
    self,
    extension::{BaseStateWithExtensions, ExtensionType, StateWithExtensions},
    state::Mint as RawMint,
};
use anchor_spl::token_interface::Mint;

use crate::errors::SaleError;

/// Extensions that only describe the token and that the DEX takes too. Every other one can move,
/// freeze, tax or block what the vault holds, or keeps the pool from opening.
fn is_harmless(kind: &ExtensionType) -> bool {
    matches!(kind, ExtensionType::MetadataPointer | ExtensionType::TokenMetadata)
}

/// A token somebody can freeze could be frozen inside the vault, after the creator has been paid.
/// Wrapped SOL cannot be burned, and it is money here, not something to sell.
pub fn check_sale_mint(mint: &InterfaceAccount<Mint>) -> Result<()> {
    let key = mint.key();
    require!(key != native_mint::ID && key != spl_token_2022::native_mint::ID, SaleError::UnsupportedMint);
    require!(mint.freeze_authority.is_none(), SaleError::FreezableMint);
    let info = mint.to_account_info();
    if *info.owner == anchor_spl::token::ID {
        return Ok(());
    }
    let data = info.try_borrow_data()?;
    let state = StateWithExtensions::<RawMint>::unpack(&data)?;
    let kinds = state.get_extension_types()?;
    require!(kinds.iter().all(is_harmless), SaleError::UnsupportedMint);
    Ok(())
}
