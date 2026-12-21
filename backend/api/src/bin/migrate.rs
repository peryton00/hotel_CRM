use hotel_crm_api::{
    config::AppConfig, local_database, migrations, routes::auth_routes::hash_password,
};
use sqlx::{PgPool, SqlitePool};
use std::path::Path;

fn read_admin_password(var: &str) -> Result<String, Box<dyn std::error::Error>> {
    let password = std::env::var(var)?;
    let trimmed = password.trim();
    if trimmed.chars().count() < 12 {
        return Err(format!("Use at least 12 characters for {var}").into());
    }
    Ok(trimmed.to_string())
}

async fn reset_admin_pg(pool: &PgPool, password: &str) -> Result<u64, Box<dyn std::error::Error>> {
    let hash = hash_password(password)?;
    let res = sqlx::query(
        "UPDATE staff_members SET pin_hash = $1, updated_at = NOW() WHERE role = 'ADMIN' AND is_active = true",
    )
    .bind(hash)
    .execute(pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err("No active administrator account found".into());
    }
    Ok(res.rows_affected())
}

async fn reset_admin_sqlite(
    pool: &SqlitePool,
    password: &str,
) -> Result<u64, Box<dyn std::error::Error>> {
    let hash = hash_password(password)?;
    let res = sqlx::query(
        "UPDATE users SET pin_hash = ?, updated_at = CURRENT_TIMESTAMP WHERE role = 'ADMIN' AND is_active = 1",
    )
    .bind(hash)
    .execute(pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err("No active administrator account found".into());
    }
    Ok(res.rows_affected())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = AppConfig::from_env();
    let arg1 = std::env::args().nth(1);
    let init_admin = arg1.as_deref() == Some("--init-admin");
    let reset_admin = arg1.as_deref() == Some("--reset-admin");

    if reset_admin {
        let password = read_admin_password("POS_ADMIN_PASSWORD")?;
        if let Some(sqlite_dir) = std::env::args().nth(2) {
            let pool = local_database::open(Path::new(&sqlite_dir))
                .await
                .map_err(|e| format!("Failed to open SQLite database: {e}"))?;
            let count = reset_admin_sqlite(&pool, &password).await?;
            println!("Local SQLite administrator password reset ({count} account(s) updated).");
            return Ok(());
        }
        if !config.is_offline_first {
            return Err(
                "Admin reset requires LOCAL_DATABASE_URL or a SQLite data directory argument"
                    .into(),
            );
        }
        let pool = PgPool::connect(&config.database_url).await?;
        migrations::LOCAL.run(&pool).await?;
        let count = reset_admin_pg(&pool, &password).await?;
        println!("Local PostgreSQL administrator password reset ({count} account(s) updated).");
        return Ok(());
    }

    if init_admin && !config.is_offline_first {
        return Err("Admin provisioning requires LOCAL_DATABASE_URL".into());
    }
    let pool = PgPool::connect(&config.database_url).await?;
    if config.is_offline_first {
        migrations::LOCAL.run(&pool).await?;
    } else {
        migrations::migrate_cloud(&pool).await?;
    }
    if init_admin {
        let password = read_admin_password("POS_INITIAL_PASSWORD")?;
        let hash = hash_password(&password)?;
        let mut tx = pool.begin().await?;
        sqlx::query("LOCK TABLE staff_members IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM staff_members WHERE role='ADMIN' AND is_active)",
        )
        .fetch_one(&mut *tx)
        .await?;
        if exists {
            return Err("An active administrator already exists".into());
        }
        let id = uuid::Uuid::from_u128(1);
        sqlx::query("INSERT INTO restaurants(id,slug,name) VALUES($1,'restaurant','Restaurant') ON CONFLICT(id) DO NOTHING")
            .bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO staff_members(restaurant_id,name,role,login_id,pin_hash) VALUES($1,'Administrator','ADMIN','admin',$2)")
            .bind(id).bind(hash).execute(&mut *tx).await?;
        tx.commit().await?;
        println!("Local administrator created.");
    }
    println!("Database migrations complete.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hotel_crm_api::routes::auth_routes::verify_password;
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn reset_admin_sqlite_updates_active_admin_and_rejects_missing_admin() {
        let pool = SqlitePoolOptions::new()
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();

        let err = reset_admin_sqlite(&pool, "NewStrongPass123!")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("No active administrator"));

        let old_hash = hash_password("OldStrongPass123!").unwrap();
        sqlx::query("INSERT INTO restaurants(id, slug, name) VALUES('r1', 'r1', 'Test')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users(id, restaurant_id, email, name, role, pin_hash, login_id, is_active) VALUES('u1', 'r1', 'admin@localhost', 'Admin', 'ADMIN', ?, 'admin', 1)",
        )
        .bind(&old_hash)
        .execute(&pool)
        .await
        .unwrap();

        let updated = reset_admin_sqlite(&pool, "NewStrongPass123!")
            .await
            .unwrap();
        assert_eq!(updated, 1);

        let stored: String = sqlx::query_scalar("SELECT pin_hash FROM users WHERE id = 'u1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(verify_password(&stored, "NewStrongPass123!"));
        assert!(!verify_password(&stored, "OldStrongPass123!"));
    }

    #[test]
    fn read_admin_password_rejects_short_password() {
        std::env::set_var("TEST_POS_SHORT_PWD", "short");
        let err = read_admin_password("TEST_POS_SHORT_PWD").unwrap_err();
        assert!(err.to_string().contains("at least 12 characters"));
        std::env::remove_var("TEST_POS_SHORT_PWD");
    }
}
