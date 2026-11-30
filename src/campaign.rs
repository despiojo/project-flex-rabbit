use std::path::Path;

use flex_scene::{Campaign, Outcome};

pub struct CampaignRun {
    campaign: Campaign,
    index: usize,
    losses: u32,
    level_steps: u64,
    outcome: Outcome,
}

impl CampaignRun {
    pub fn new(campaign: Campaign) -> Self {
        Self {
            campaign,
            index: 0,
            losses: 0,
            level_steps: 0,
            outcome: Outcome::Playing,
        }
    }

    pub fn current_level(&self) -> &Path {
        &self.campaign.levels[self.index]
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn level_count(&self) -> usize {
        self.campaign.levels.len()
    }

    pub fn losses(&self) -> u32 {
        self.losses
    }

    pub fn level_steps(&self) -> u64 {
        self.level_steps
    }

    pub fn outcome(&self) -> Outcome {
        self.outcome
    }

    pub fn on_outcome(&mut self, outcome: Outcome) {
        if self.outcome != Outcome::Lost && outcome == Outcome::Lost {
            self.losses = self.losses.saturating_add(1);
        }
        self.outcome = outcome;
    }

    pub fn add_steps(&mut self, steps: u32) {
        if self.outcome == Outcome::Playing {
            self.level_steps = self.level_steps.saturating_add(steps as u64);
        }
    }

    pub fn advance(&mut self) -> bool {
        if self.outcome != Outcome::Won || self.index + 1 >= self.campaign.levels.len() {
            return false;
        }
        self.index += 1;
        self.level_steps = 0;
        self.outcome = Outcome::Playing;
        true
    }

    pub fn restart_level(&mut self) {
        self.level_steps = 0;
        self.outcome = Outcome::Playing;
    }

    pub fn restart_campaign(&mut self) {
        self.index = 0;
        self.losses = 0;
        self.level_steps = 0;
        self.outcome = Outcome::Playing;
    }

    pub fn is_final_level(&self) -> bool {
        self.index + 1 == self.campaign.levels.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn stub() -> Campaign {
        Campaign {
            name: "stub".into(),
            levels: vec![PathBuf::from("one.json"), PathBuf::from("two.json")],
        }
    }

    #[test]
    fn progression_requires_wins_and_restarts_keep_or_reset_the_right_state() {
        let mut run = CampaignRun::new(stub());
        assert_eq!(run.current_level(), Path::new("one.json"));
        assert!(!run.advance());
        run.add_steps(12);
        run.on_outcome(Outcome::Lost);
        run.on_outcome(Outcome::Lost);
        assert_eq!(run.losses(), 1);
        assert_eq!(run.level_steps(), 12);

        run.restart_level();
        assert_eq!(run.losses(), 1);
        assert_eq!(run.level_steps(), 0);
        run.add_steps(7);
        run.on_outcome(Outcome::Won);
        assert!(run.advance());
        assert_eq!(run.current_level(), Path::new("two.json"));
        assert_eq!(run.level_steps(), 0);
        assert!(!run.advance());

        run.add_steps(9);
        run.on_outcome(Outcome::Lost);
        run.restart_campaign();
        assert_eq!(run.current_level(), Path::new("one.json"));
        assert_eq!(run.losses(), 0);
        assert_eq!(run.level_steps(), 0);
        assert_eq!(run.outcome(), Outcome::Playing);
    }
}
