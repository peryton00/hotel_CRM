//! Opt-in P0 baseline. Uses fresh synthetic SQLite only; never loads .env.
//! Timings are observations, while response contents are hard correctness gates.
use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use hotel_crm_api::{local_database, sqlite_staff};
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Instant,
};
use tower::ServiceExt;
use tracing_subscriber::{
    layer::{Context, SubscriberExt},
    Layer,
};
use uuid::Uuid;

#[derive(Clone)]
struct QueryCounter(Arc<AtomicUsize>);
impl<S: tracing::Subscriber> Layer<S> for QueryCounter {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

async fn request(app: &Router, path: &str, token: &str, body: Option<Value>) -> (u16, Vec<u8>) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(if body.is_some() { "POST" } else { "GET" })
                .uri(format!("/api/v1/{path}"))
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 32 * 1024 * 1024)
        .await
        .unwrap();
    (status, bytes.to_vec())
}

async fn seed(pool: &SqlitePool, rid: &str, n: i64, clock: &str) {
    // Set-based deterministic IDs and three items/order. No sockets, message sends or sync workers.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO menu_categories(id,restaurant_id,name,slug) VALUES('p0-cat',?,'P0','p0')",
    )
    .bind(rid)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<500)
        INSERT INTO menu_items(id,restaurant_id,category_id,name,price_paise,base_price_paise)
        SELECT 'p0-menu-'||n,?,'p0-cat','Synthetic dish '||n,10000,10000 FROM seq",
    )
    .bind(rid)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<100)
        INSERT INTO tables(id,restaurant_id,number,table_number,qr_token,qr_code_identifier,status,capacity)
        SELECT 'p0-table-'||n,?,'P0-'||n,'P0-'||n,'p0-qr-'||n,'p0-qr-'||n,'AVAILABLE',4 FROM seq",
    )
    .bind(rid)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?)
        INSERT INTO customers(id,restaurant_id,name,phone)
        SELECT 'p0-customer-'||n,?,'Synthetic Guest '||n,printf('000%07d',n) FROM seq",
    )
    .bind((n / 10).max(1))
    .bind(rid)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?)
        INSERT INTO orders(id,restaurant_id,order_number,table_id,seating_session_id,status,payment_status,
            subtotal_paise,tax_paise,total_amount_paise,created_at,updated_at)
        SELECT printf('p0-order-%08d',n),?,printf('P0-%08d',n),'p0-table-'||((n-1)%100+1),
            'p0-session-'||((n-1)/3),CASE WHEN n<=30 THEN 'ACCEPTED' ELSE 'COMPLETED' END,
            CASE WHEN n<=30 THEN 'UNPAID' ELSE 'PAID' END,30000,1500,31500,
            datetime(?,'-'||n||' minutes'),datetime(?,'-'||n||' minutes') FROM seq")
        .bind(n).bind(rid).bind(clock).bind(clock).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO order_items(id,order_id,menu_item_id,name,unit_price_paise,quantity,item_total_paise,subtotal_paise,tax_paise,total_paise)
        SELECT o.id||'-item-'||v.n,o.id,'p0-menu-'||v.n,'Synthetic dish '||v.n,10000,1,10000,10000,500,10500
        FROM orders o CROSS JOIN (SELECT 1 n UNION ALL SELECT 2 UNION ALL SELECT 3) v WHERE o.id LIKE 'p0-order-%'")
        .execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    sqlx::query("ANALYZE").execute(pool).await.unwrap();
}

fn percentile(samples: &[f64], fraction: f64) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() as f64 * fraction).ceil() as usize).saturating_sub(1)]
}

#[tokio::test]
#[ignore = "P0 opt-in synthetic baseline; cargo test --test performance_baseline -- --ignored --nocapture"]
async fn sqlite_read_baseline_and_contract() {
    let counter = QueryCounter(Arc::new(AtomicUsize::new(0)));
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(counter.clone()))
        .unwrap();
    let quick = std::env::var("P0_QUICK").as_deref() == Ok("1");
    let sizes = if quick {
        vec![1000]
    } else {
        vec![1000, 10000, 100000]
    };
    let output = std::env::var_os("P0_RESULTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../performance-results")
        });
    std::fs::create_dir_all(&output).unwrap();
    let clock = chrono::Utc::now().to_rfc3339();
    let mut results = Vec::new();
    for n in sizes {
        // Fresh per dataset; cannot target an existing till path through environment variables.
        let dir = std::env::temp_dir().join(format!("hotel-crm-p0-{}", Uuid::new_v4()));
        let pool = local_database::open(&dir).await.unwrap();
        let app = sqlite_staff::routes(pool.clone());
        let (status, auth) = request(
            &app,
            "auth/setup",
            "",
            Some(json!({
                "login_id":"admin","password":"synthetic-p0-password-123","phone":"0000000000"
            })),
        )
        .await;
        assert_eq!(status, 200, "setup: {}", String::from_utf8_lossy(&auth));
        let auth: Value = serde_json::from_slice(&auth).unwrap();
        let token = auth["data"]["token"].as_str().unwrap();
        let rid = auth["data"]["user"]["restaurant_id"].as_str().unwrap();
        seed(&pool, rid, n, &clock).await;
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM orders WHERE id LIKE 'p0-order-%'")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(rows.len(), n as usize);
        let mut cases = Vec::new();
        for limit in [10, 50, 100] {
            let path = format!("orders?limit={limit}");
            request(&app, &path, token, None).await; // warm-up excluded
            let mut times = Vec::new();
            let mut queries = Vec::new();
            let mut response_bytes = 0;
            for _ in 0..if quick { 5 } else { 30 } {
                let before = counter.0.load(Ordering::Relaxed);
                let start = Instant::now();
                let (status, bytes) = request(&app, &path, token, None).await;
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                queries.push(counter.0.load(Ordering::Relaxed) - before);
                response_bytes = bytes.len();
                assert_eq!(status, 200);
                let value: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(value["data"]["total"], n);
                let orders = value["data"]["items"].as_array().unwrap();
                assert_eq!(orders.len(), limit);
                for (index, order) in orders.iter().enumerate() {
                    assert_eq!(order["id"], format!("p0-order-{:08}", index + 1));
                    assert_eq!(order["total_amount_paise"], 31500);
                    assert_eq!(order["items"].as_array().unwrap().len(), 3);
                }
            }
            assert!(
                queries.iter().all(|v| *v > 0),
                "SQL instrumentation must be working"
            );
            cases.push(
                json!({"limit":limit,"samples":times.len(),"p50_ms":percentile(&times,0.5),
                "p95_ms":percentile(&times,0.95),"p99_ms":percentile(&times,0.99),
                "sql_statements":queries,"response_bytes":response_bytes}),
            );
        }
        // Page-boundary correctness, not a duplicated implementation of listing.
        let (status, bytes) = request(&app, "orders?limit=10&page=2", token, None).await;
        assert_eq!(status, 200);
        let second: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(second["data"]["items"][0]["id"], "p0-order-00000011");
        let (denied, _) = request(&app, "orders", "not-a-session", None).await;
        assert_eq!(denied, 401);
        let plan=sqlx::query("EXPLAIN QUERY PLAN SELECT id FROM orders WHERE restaurant_id=? ORDER BY created_at DESC,rowid DESC LIMIT 100")
            .bind(rid).fetch_all(&pool).await.unwrap().iter().map(|r|r.get::<String,_>("detail")).collect::<Vec<_>>();
        let backup = local_database::create_backup(&pool, &dir, "p0-baseline")
            .await
            .unwrap();
        let start = Instant::now();
        local_database::verify_backup(std::path::Path::new(&backup.path))
            .await
            .unwrap();
        let validation_ms = start.elapsed().as_secs_f64() * 1000.0;
        results.push(json!({"orders":n,"items":n*3,"catalog_items":500,"tables":100,
            "customers":n/10,"cases":cases,"representative_order_plan":plan,
            "backup_validation_ms":validation_ms,"backup_bytes":std::fs::metadata(&backup.path).unwrap().len(),
            "database_bytes":std::fs::metadata(dir.join("restaurant.sqlite3")).unwrap().len()}));
        drop(app);
        pool.close().await;
        // Remove only the directory created by this test, after all handles are closed.
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(output.join("sqlite-baseline.json"),serde_json::to_vec_pretty(&json!({
            "fixture_clock":clock,"profile":if cfg!(debug_assertions){"debug"}else{"release"},
            "scope":"in-process authenticated Axum reads; no HTTP transport; SQL counts include auth",
            "unmeasured":["peak RSS","pool wait","browser long tasks","production network latency"],
            "results":results
        })).unwrap()).unwrap();
    }
    println!(
        "P0 SQLite baseline and correctness gates passed; {}",
        output.display()
    );
}

