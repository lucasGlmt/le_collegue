use std::collections::BTreeMap;
use std::sync::Arc;

use client::{Api, Error};
use gpui::{Context, Entity, Task};
use protocol::{AccountDetails, Administration, Budget, NewAccount, Text, ToolChoice};
use uuid::Uuid;

use super::{Live, ask};

/// What agents cost and how they are set up, kept up to date.
pub struct Overview {
    api: Arc<dyn Api>,
    /// `None` until it is known.
    known: Option<Administration>,
    error: Option<Error>,
    /// Asks everything again.
    wake: async_channel::Sender<()>,
    /// Stops when dropped.
    _refresh: Task<()>,
}

impl Overview {
    pub fn new(api: Arc<dyn Api>, live: &Entity<Live>, cx: &mut Context<Self>) -> Self {
        // Holds at most one wake-up: enough, as everything is asked again.
        let (wake, woken) = async_channel::bounded(1);
        cx.subscribe(live, |this, _, _, _| this.refresh()).detach();

        let refresh = cx.spawn(async move |this, cx| {
            while let Ok(asked) = this.update(cx, |this, cx| {
                ask(&this.api, cx, |api| api.administration())
            }) {
                let answer = asked.await;
                let updated = this.update(cx, |this, cx| {
                    match answer {
                        Ok(administration) => {
                            this.known = Some(administration);
                            this.error = None;
                        }
                        // What is already known stays visible.
                        Err(error) => this.error = Some(error),
                    }
                    cx.notify();
                });
                if updated.is_err() || woken.recv().await.is_err() {
                    break;
                }
            }
        });
        Self {
            api,
            known: None,
            error: None,
            wake,
            _refresh: refresh,
        }
    }

    fn refresh(&self) {
        // Fails if this is already planned.
        let _ = self.wake.try_send(());
    }

    pub fn known(&self) -> Option<&Administration> {
        self.known.as_ref()
    }

    /// Why this may be outdated.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    /// Makes agents ask again before reading a site.
    pub fn distrust_site(&self, site: String, cx: &mut Context<Self>) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.distrust_site(&site))
    }

    /// Fills in the settings of a plugin and starts it.
    pub fn set_up_plugin(
        &self,
        id: String,
        values: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.set_up_plugin(&id, &values))
    }

    /// Adds an account to a plugin and starts it.
    pub fn add_account(
        &self,
        plugin: String,
        new: NewAccount,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.add_account(&plugin, &new))
    }

    /// Renames an account and chooses who can use it.
    pub fn change_account(
        &self,
        id: String,
        new: AccountDetails,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.change_account(&id, &new))
    }

    /// Chooses the tools of an account that colleagues can use.
    pub fn choose_tools(
        &self,
        id: String,
        new: ToolChoice,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.choose_tools(&id, &new))
    }

    /// Stops an account and forgets its settings.
    pub fn remove_plugin(&self, id: String, cx: &mut Context<Self>) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.remove_plugin(&id))
    }

    /// Checks that a plugin works: with these settings, or its own ones if there
    /// are none.
    pub fn test_plugin(
        &self,
        id: String,
        values: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Text, Error>> {
        ask(&self.api, cx, move |api| api.test_plugin(&id, &values))
    }

    /// Chooses after how many days without the human all colleagues go on leave.
    pub fn set_auto_leave(
        &self,
        days: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.set_auto_leave(days))
    }

    /// Chooses the commands that can't be run on computers.
    pub fn block_commands(
        &self,
        commands: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.block_commands(&commands))
    }

    /// Changes what all colleagues can spend together each month.
    pub fn set_budget(&self, budget: Budget, cx: &mut Context<Self>) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.set_budget(budget))
    }

    /// Changes what a colleague can spend each month, in millionths of a dollar.
    pub fn set_cap(
        &self,
        colleague: Uuid,
        cap: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        self.change(cx, move |api| api.set_cap(colleague, cap))
    }

    fn change(
        &self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&dyn Api) -> Result<(), Error> + Send + 'static,
    ) -> Task<Result<(), Error>> {
        let saved = ask(&self.api, cx, change);
        cx.spawn(async move |this, cx| {
            saved.await?;
            // Fails if the screen was closed.
            let _ = this.update(cx, |this, _| this.refresh());
            Ok(())
        })
    }
}
