use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, FromRow)]
pub struct UserProfile {
    pub id: Uuid,
    pub full_name: String,
    pub email: Option<String>,
    pub headline: Option<String>,
    pub professional_summary: Option<String>,
    pub phone: Option<String>,
    pub location: Option<String>,
    pub linkedin_url: Option<String>,
    pub github_url: Option<String>,
    pub portfolio_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct ProfileInput {
    pub full_name: String,
    pub email: Option<String>,
    pub headline: Option<String>,
    pub professional_summary: Option<String>,
    pub phone: Option<String>,
    pub location: Option<String>,
    pub linkedin_url: Option<String>,
    pub github_url: Option<String>,
    pub portfolio_url: Option<String>,
}

impl ProfileInput {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.full_name.trim().is_empty() {
            return Err("Full name is required");
        }

        if self.full_name.trim().len() > 150 {
            return Err("Full name must not exceed 150 characters");
        }

        if let Some(email) = &self.email {
            if !email.trim().is_empty() && (!email.contains('@') || !email.contains('.')) {
                return Err("Please provide a valid email address");
            }
        }

        Ok(())
    }
}
