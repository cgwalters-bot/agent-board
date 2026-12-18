//! Pass-local admission for authenticated GitHub requests. No probes or retries.

use super::*;

/// A machine-readable stop reason in the pass outcome, not an upstream message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Degradation {
    CredentialAuthenticationLost,
}

impl Degradation {
    pub(super) const MESSAGE: &str = "GitHub credential authentication lost";
}

impl std::fmt::Display for Degradation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(Self::MESSAGE)
    }
}

impl std::error::Error for Degradation {}

pub(super) struct Guarded<'a, C> {
    pub(super) inner: &'a C,
    pub(super) lost: Option<&'a Cell<bool>>,
}

impl<C> Guarded<'_, C> {
    fn admit(&self) -> Result<()> {
        if self.lost.is_some_and(Cell::get) {
            return Err(stopped());
        }
        Ok(())
    }

    fn observe<T>(&self, result: Result<T>) -> Result<T> {
        match (self.lost, result) {
            (Some(lost), Err(error)) if error.is::<crate::github::HttpAuthenticationRejected>() => {
                lost.set(true);
                // Keep the HTTP refusal distinct from a later local admission stop.
                Err(error.context(Degradation::CredentialAuthenticationLost))
            }
            (_, result) => result,
        }
    }

    fn blocking<T>(&self, send: impl FnOnce() -> Result<T>) -> Result<T> {
        self.admit()?;
        self.observe(send())
    }
}

fn stopped() -> anyhow::Error {
    anyhow::Error::from(crate::github::AuthenticationRequired)
        .context(Degradation::CredentialAuthenticationLost)
}

impl<C: Rest> Rest for Guarded<'_, C> {
    fn check_request_admission(&self) -> Result<()> {
        self.admit()?;
        self.inner.check_request_admission()
    }

    fn token_expiration(&self) -> Option<OffsetDateTime> {
        self.inner.token_expiration()
    }

    fn network_requests(&self) -> Option<usize> {
        self.inner.network_requests()
    }

    fn cache_context(&self) -> Option<String> {
        self.inner.cache_context()
    }

    fn revalidated_listing(&self, url: &str, body: &Value) {
        self.inner.revalidated_listing(url, body);
    }

    fn share_left(&self) -> Option<usize> {
        self.inner.share_left()
    }

    fn under_way(&self, on: bool) {
        self.inner.under_way(on);
    }

    fn route_pool(&self, rooms: Vec<(String, f64)>) -> Option<Result<String, String>> {
        self.inner.route_pool(rooms)
    }

    fn start_kind(&self, kind: &str) {
        self.inner.start_kind(kind);
    }

    fn preview_pool_start(&self, pool: &str) {
        self.inner.preview_pool_start(pool);
    }

    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.blocking(|| self.inner.get(url, validator))
    }

    fn get_fresh(&self, url: &str) -> Result<RestResponse> {
        self.blocking(|| self.inner.get_fresh(url))
    }

    fn get_live(&self, url: &str) -> Result<RestResponse> {
        self.blocking(|| self.inner.get_live(url))
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.blocking(|| self.inner.send(method, url, body))
    }

    fn send_observed(
        &self,
        method: &str,
        url: &str,
        body: &Value,
        attempted: &dyn Fn(),
    ) -> Result<(u16, Value)> {
        self.blocking(|| self.inner.send_observed(method, url, body, attempted))
    }

    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.blocking(|| self.inner.download(url, limit))
    }
}

impl<C: Transport> Transport for Guarded<'_, C> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.blocking(|| self.inner.graphql(query, variables))
    }
}

impl<C: crate::github::GraphQl> crate::github::GraphQl for Guarded<'_, C> {
    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.admit()?;
        self.observe(self.inner.graphql(query, variables).await)
    }
}

// Broker calls don't use either GitHub credential.
impl<C: Broker> Broker for Guarded<'_, C> {
    fn usage(&self, url: &str) -> Result<Value> {
        self.inner.usage(url)
    }

    fn grant(&self, url: &str) -> Result<Value> {
        self.inner.grant(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::HttpAuthenticationRejected;

    #[test]
    fn only_the_rejected_request_carries_http_refusal_evidence() {
        let lost = Cell::new(false);
        let guard = Guarded {
            inner: &(),
            lost: Some(&lost),
        };
        let rejected = guard
            .blocking(|| Err::<(), _>(HttpAuthenticationRejected.into()))
            .unwrap_err();
        assert!(rejected.is::<Degradation>() && rejected.is::<HttpAuthenticationRejected>());

        let blocked = guard
            .blocking::<()>(|| panic!("request after 401"))
            .unwrap_err();
        assert!(blocked.is::<Degradation>() && !blocked.is::<HttpAuthenticationRejected>());
    }
}
