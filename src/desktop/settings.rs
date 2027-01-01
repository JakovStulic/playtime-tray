use playtime_tray::storage::Reminders;
use std::num::NonZeroU32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Delivery {
    #[default]
    Idle,
    Testing,
    Sent,
    Failed,
}

pub(super) struct Apps {
    pub rows: Vec<(super::AppId, String)>,
    pub query: String,
    pub save_failed: bool,
}

pub(super) struct Form {
    pub limit: String,
    pub lead: String,
    pub warn: bool,
    pub at_limit: bool,
    pub sound: bool,
}

impl Form {
    pub fn new(limit: Option<u32>, reminders: Reminders) -> Self {
        let warn = reminders.warning_minutes > 0;
        let lead = if warn {
            reminders.warning_minutes
        } else {
            let default = Reminders::default().warning_minutes;
            limit.map_or(default, |m| m.saturating_sub(1).clamp(1, default))
        };
        Self {
            limit: limit.map(|m| m.to_string()).unwrap_or_default(),
            lead: lead.to_string(),
            warn,
            at_limit: reminders.at_limit,
            sound: reminders.sound,
        }
    }

    pub fn parse(&self) -> Result<(NonZeroU32, Reminders), &'static str> {
        let limit = self
            .limit
            .trim()
            .parse::<NonZeroU32>()
            .map_err(|_| "Enter a daily limit in whole minutes above zero.")?;
        let warning_minutes = if self.warn {
            let lead = self
                .lead
                .trim()
                .parse::<NonZeroU32>()
                .map_err(|_| "Enter a positive warning time or switch the warning off.")?;
            if lead >= limit {
                return Err("Choose a warning shorter than the limit or turn it off.");
            }
            lead.get()
        } else {
            0
        };
        Ok((
            limit,
            Reminders {
                warning_minutes,
                at_limit: self.at_limit,
                sound: self.sound,
            },
        ))
    }
}
