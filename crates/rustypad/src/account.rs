//! The account as the window and its popup both see it.

use std::path::PathBuf;

use gpui_kit::*;

use crate::sync::{self, Account, Fault, Note};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Resting,
    Working,
    Offline,
    /// Not everything could be sent, and why.
    Trouble(String),
}

pub enum HubEvent {
    /// Now, not at the next turn.
    Sync,
    /// Another account is in use, or none, or other things are to be synced.
    Changed,
    /// A deleted note is to be opened again.
    TakeBack(Note),
}

pub struct Hub {
    pub file: PathBuf,
    /// Of the one signed in, or of the one last signed in.
    pub account: Option<Account>,
    pub status: Status,
    /// Counts sign-ins and sign-outs: a round that began before one is not for the account in use.
    pub turn: u64,
}

impl EventEmitter<HubEvent> for Hub {}

impl Hub {
    pub fn new(dir: PathBuf) -> Self {
        Self { file: sync::file(&dir), account: None, status: Status::Resting, turn: 0 }
    }

    pub fn signed_in(&self) -> Option<&Account> {
        self.account.as_ref().filter(|a| a.signed_in())
    }

    pub fn save(&self, cx: &App) {
        let (Some(account), file) = (self.account.clone(), self.file.clone()) else { return };
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = sync::save(&file, &account) {
                    log::warn!("sinkron.dat: {e}");
                }
            })
            .detach();
    }

    pub fn enter(&mut self, mut account: Account, cx: &mut Context<Self>) {
        if let Some(old) = &self.account {
            account.resume(old);
        }
        self.account = Some(account);
        self.status = Status::Resting;
        self.changed(cx);
    }

    /// `forget`: the account is no more, and nothing of it is kept.
    pub fn leave(&mut self, forget: bool, cx: &mut Context<Self>) {
        if let Some(account) = &mut self.account {
            account.sign_out();
            if forget {
                *account = Account::default();
            }
        }
        self.status = Status::Resting;
        self.changed(cx);
    }

    pub fn choose(&mut self, what: impl FnOnce(&mut Account), cx: &mut Context<Self>) {
        if let Some(account) = &mut self.account {
            what(account);
            account.look_again();
            self.changed(cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        self.save(cx);
        cx.emit(HubEvent::Changed);
        cx.notify();
    }

    /// In a few words, for the status bar and the popup.
    pub fn says(&self) -> String {
        match &self.status {
            Status::Working => "Menyinkronkan…".into(),
            Status::Offline => "Offline".into(),
            Status::Trouble(_) => "Sinkron perlu dicek".into(),
            Status::Resting => match self.signed_in().map(|a| a.last) {
                None => "Belum masuk".into(),
                Some(0) => "Menunggu sinkron pertama".into(),
                Some(_) => "Tersinkron".into(),
            },
        }
    }

    pub fn troubled(&mut self, fault: Fault) {
        match fault {
            Fault::Offline => self.status = Status::Offline,
            Fault::SignedOut => {
                if let Some(account) = &mut self.account {
                    account.sign_out();
                }
                self.status = Status::Trouble(fault.to_string());
            }
            fault => self.status = Status::Trouble(fault.to_string()),
        }
    }
}
