//! The sites that agents read without asking.

use protocol::Update;
use skills::web::domain;

use super::{Supervisor, SupervisorError, lock};

impl Supervisor {
    /// Lets all agents read a site and its subdomains without asking. Those
    /// already waiting for an approval still do.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::InvalidSite`] or [`SupervisorError::Store`].
    pub fn trust_site(&self, site: &str) -> Result<(), SupervisorError> {
        let site = domain(site).map_err(SupervisorError::InvalidSite)?;
        self.change_sites(|store| store.save_site(&site))
    }

    /// Agents ask again before reading a site. Does nothing if they already did.
    ///
    /// # Errors
    ///
    /// Same as [`trust_site`](Self::trust_site).
    pub fn distrust_site(&self, site: &str) -> Result<(), SupervisorError> {
        let site = domain(site).map_err(SupervisorError::InvalidSite)?;
        self.change_sites(|store| store.delete_site(&site))
    }

    fn change_sites(
        &self,
        change: impl FnOnce(&mut store::Store) -> Result<(), store::StoreError>,
    ) -> Result<(), SupervisorError> {
        // Two changes at once must not be applied in another order.
        let _changing = lock(&self.assigning);
        change(&mut self.store())?;
        self.apply_sites()?;
        self.publish(Update::Everything);
        Ok(())
    }

    /// Gives the stored sites to the agents.
    pub(super) fn apply_sites(&self) -> Result<(), SupervisorError> {
        let sites = self.store().sites()?;
        self.factory.trust(sites);
        Ok(())
    }
}
