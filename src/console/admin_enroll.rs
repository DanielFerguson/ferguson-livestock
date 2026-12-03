use laravel::console::{Console, command};
use laravel::model::{create, update};
use rand::Rng;
use rand::distr::Alphanumeric;

use crate::config::shop::ShopConfig;
use crate::models::User;

/// Create or update the admin account and optionally generate recovery codes.
#[command("admin:enroll")]
pub async fn admin_enroll(
    /// Admin email address (defaults to SHOP_ADMIN_EMAIL).
    #[arg(long)]
    email: Option<String>,
    /// Admin display name.
    #[arg(long)]
    name: Option<String>,
    /// Admin password (hashed with bcrypt).
    #[arg(long)]
    password: Option<String>,
    /// Generate a fresh set of 8 single-use recovery codes and print them once.
    #[arg(long)]
    recovery_codes: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let default_email = laravel::config()
        .section::<ShopConfig>()
        .admin_email
        .clone()
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| "admin@fergusonlivestock.com.au".to_owned());

    let email = match email {
        Some(raw) => raw.trim().to_ascii_lowercase(),
        None => console
            .ask("Admin email address")
            .default(&default_email)
            .required(true)
            .await?
            .trim()
            .to_ascii_lowercase(),
    };

    if !email.contains('@') {
        return Err(laravel::Error::msg("Enter a valid email address."));
    }

    let existing = User::query()
        .filter(laravel::db::raw!("lower(email) = {email}"))
        .first()
        .await?;

    let default_name = existing
        .as_ref()
        .map(|u| u.name.clone())
        .unwrap_or_else(|| "Daniel Ferguson".to_owned());

    let name = match name {
        Some(raw) => raw.trim().to_owned(),
        None => console
            .ask("Admin name")
            .default(&default_name)
            .required(true)
            .await?
            .trim()
            .to_owned(),
    };

    let password_input = match password {
        Some(raw) => Some(raw),
        None => {
            if existing.is_none() {
                Some(
                    console
                        .password("Choose a password (at least 8 characters)")
                        .required(true)
                        .validate(|pw: &String| {
                            if pw.chars().count() >= 8 {
                                Ok(())
                            } else {
                                Err("Use at least 8 characters.")
                            }
                        })
                        .await?,
                )
            } else if console
                .confirm("Update password for existing admin user?")
                .default(false)
                .await?
            {
                Some(
                    console
                        .password("New password (at least 8 characters)")
                        .required(true)
                        .validate(|pw: &String| {
                            if pw.chars().count() >= 8 {
                                Ok(())
                            } else {
                                Err("Use at least 8 characters.")
                            }
                        })
                        .await?,
                )
            } else {
                None
            }
        }
    };

    let mut user = match existing {
        Some(mut found) => {
            if let Some(pw) = password_input.as_deref() {
                update!(found {
                    name: name.clone(),
                    email: email.clone(),
                    password: pw,
                    email_verified_at: found.email_verified_at.or_else(|| Some(laravel::now().timestamp())),
                })
                .await?;
            } else {
                update!(found {
                    name: name.clone(),
                    email: email.clone(),
                    email_verified_at: found.email_verified_at.or_else(|| Some(laravel::now().timestamp())),
                })
                .await?;
            }
            console.success(format!("Updated admin account {}.", found.email));
            found
        }
        None => {
            let pw = password_input
                .as_deref()
                .ok_or_else(|| laravel::Error::msg("A password is required when creating a new admin account."))?;

            let created = create!(User {
                name: name.clone(),
                email: email.clone(),
                password: pw,
                email_verified_at: Some(laravel::now().timestamp()),
            })
            .await?;
            console.success(format!("Created admin account {}.", created.email));
            created
        }
    };

    let generate_codes = if recovery_codes {
        true
    } else {
        console
            .confirm("Generate fresh single-use recovery codes?")
            .default(user.app_authentication_recovery_codes.is_none())
            .await?
    };

    if generate_codes {
        let codes = generate_recovery_codes();
        let serialized = serde_json::to_string(&codes)?;
        update!(user {
            app_authentication_recovery_codes: Some(serialized),
        })
        .await?;
        console.new_line();
        console.info("Save these single-use recovery codes somewhere safe (shown once):");
        for code in &codes {
            console.line(format!("  {code}"));
        }
    }

    Ok(())
}

fn generate_recovery_codes() -> Vec<String> {
    let mut codes = Vec::with_capacity(8);
    let mut rng = rand::rng();

    for _ in 0..8 {
        let raw: String = (&mut rng)
            .sample_iter(&Alphanumeric)
            .take(8)
            .map(char::from)
            .collect::<String>()
            .to_ascii_uppercase();
        codes.push(format!("{}-{}", &raw[..4], &raw[4..]));
    }

    codes
}
