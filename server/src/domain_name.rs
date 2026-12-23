//! Keeps the home's domain name pointing at its current address.

use url::Url;

/// Calls the domain provider's update link now and every five minutes. The provider sees where
/// the call comes from. Never returns.
pub async fn keep_updated(_update_link: Url) {
    unimplemented!()
}
