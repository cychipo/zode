use std::future::Future;
use std::pin::Pin;

use anyhow::Result;
use gpui::AsyncApp;

/// A provider for credentials.
///
/// Used to abstract over reading and writing credentials to some form of
/// persistence (like the system keychain).
pub trait CredentialsProvider: Send + Sync {
    /// Reads the credentials from the provider.
    fn read_credentials<'a>(
        &'a self,
        url: &'a str,
        cx: &'a AsyncApp,
    ) -> Pin<Box<dyn Future<Output = Result<Option<(String, Vec<u8>)>>> + 'a>>;

    /// Writes the credentials to the provider.
    fn write_credentials<'a>(
        &'a self,
        url: &'a str,
        username: &'a str,
        password: &'a [u8],
        cx: &'a AsyncApp,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + 'a>>;

    /// Deletes the credentials from the provider. Nothing stored for `url` is
    /// not an error, so a delete can be repeated.
    fn delete_credentials<'a>(
        &'a self,
        url: &'a str,
        cx: &'a AsyncApp,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + 'a>>;

    /// Reads the secret stored for `url` under `username`, and no one else's.
    ///
    /// The macOS keychain and Windows Credential Manager keep one item per
    /// url, so this is [`Self::read_credentials`] answered only when its
    /// username matches. The Linux secret service keeps one item per url
    /// *and* username, where a read by url alone returns whichever comes
    /// first; a provider backed by it overrides this to search both.
    fn read_credentials_for_user<'a>(
        &'a self,
        url: &'a str,
        username: &'a str,
        cx: &'a AsyncApp,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>>> + 'a>> {
        Box::pin(async move {
            Ok(self
                .read_credentials(url, cx)
                .await?
                .and_then(|(owner, secret)| (owner == username).then_some(secret)))
        })
    }

    /// Deletes the item stored for `url` under `username`, and leaves any
    /// other account's item alone. Nothing stored for `username` is not an
    /// error. Overridden for the same keychains as
    /// [`Self::read_credentials_for_user`].
    fn delete_credentials_for_user<'a>(
        &'a self,
        url: &'a str,
        username: &'a str,
        cx: &'a AsyncApp,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + 'a>> {
        Box::pin(async move {
            if self
                .read_credentials_for_user(url, username, cx)
                .await?
                .is_some()
            {
                self.delete_credentials(url, cx).await?;
            }
            Ok(())
        })
    }
}
