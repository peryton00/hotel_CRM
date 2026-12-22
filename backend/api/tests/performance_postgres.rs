//! Run only on a fresh, disposable, loopback PostgreSQL database named p0_*.
use axum::{routing::get, Router};
use hotel_crm_api::{
    migrations, models::common::PaginationQuery, repositories::OrderRepository,
    routes::public_routes::stream_public_restaurant_status,
};
use serde_json::{json, Value};
use sqlx::{
    postgres::{PgConnectOptions, PgPoolOptions},
    PgPool,
};
use std::{
    path::PathBuf,
    str::FromStr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tracing_subscriber::{
    layer::{Context, SubscriberExt},
    Layer,
};
use uuid::Uuid;

#[derive(Clone)]
struct Counter(Arc<AtomicUsize>);
impl<S: tracing::Subscriber> Layer<S> for Counter {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}
fn guarded_options() -> PgConnectOptions {
    let url = std::env::var("P0_PG_URL")
        .expect("P0_PG_URL must identify a fresh disposable loopback p0_* database");
    let options = PgConnectOptions::from_str(&url).expect("invalid P0_PG_URL");
    assert!(
        matches!(options.get_host(), "127.0.0.1" | "localhost" | "::1"),
        "remote database rejected"
    );
    assert!(
        options.get_database().unwrap_or("").starts_with("p0_"),
        "database name must start with p0_"
    );
    options
}
async fn pool(options: PgConnectOptions) -> PgPool {
    PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(15))
        .connect_with(options)
        .await
        .expect("cannot connect to disposable PostgreSQL")
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Runtime::new().unwrap()
}

#[test]
#[ignore = "requires fresh loopback P0_PG_URL database named p0_*"]
fn postgres_and_status_stream_baseline() {
    let options = guarded_options();
    let counter = Counter(Arc::new(AtomicUsize::new(0)));
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(counter.clone()))
        .unwrap();
    let quick = std::env::var("P0_QUICK").as_deref() == Ok("1");
    let output = std::env::var_os("P0_RESULTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../performance-results")
        });
    std::fs::create_dir_all(&output).unwrap();
    let mut results=runtime().block_on(async {
        let db=pool(options.clone()).await;
        let existing:i64=sqlx::query_scalar("SELECT count(*) FROM information_schema.tables WHERE table_schema='public'")
            .fetch_one(&db).await.unwrap();
        assert_eq!(existing,0,"refusing to migrate or seed a nonempty database; create a new p0_* database");
        migrations::LOCAL.run(&db).await.unwrap();
        let mut results=Vec::new();
        for n in if quick {vec![1000_i64]} else {vec![1000,10000,100000]} {
            let rid=Uuid::new_v4();
            sqlx::query("INSERT INTO restaurants(id,slug,name) VALUES($1,$2,'P0 synthetic')")
                .bind(rid).bind(rid.to_string()).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO orders(id,restaurant_id,order_number,status,payment_status,subtotal_paise,tax_paise,total_amount_paise,created_at)
                SELECT md5($1::text||'-'||n)::uuid,$1,'P0-'||n,'completed','paid',30000,1500,31500,now()-n*interval '1 minute' FROM generate_series(1,$2::bigint) n")
                .bind(rid).bind(n).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO order_items(order_id,name,unit_price_paise,quantity,subtotal_paise,tax_paise,total_paise)
                SELECT o.id,'Synthetic dish '||n,10000,1,10000,500,10500 FROM orders o CROSS JOIN generate_series(1,3) n WHERE o.restaurant_id=$1")
                .bind(rid).execute(&db).await.unwrap();
            sqlx::query("ANALYZE").execute(&db).await.unwrap();
            let mut cases=Vec::new();
            for limit in [10,50,100] {
                OrderRepository::list_orders(&db,rid,None,Some(0),PaginationQuery{page:Some(1),limit:Some(limit)}).await.unwrap();
                let mut samples=Vec::new();
                let mut counts=Vec::new();
                let mut bytes=0;
                for _ in 0..if quick {5} else {30} {
                    let before=counter.0.load(Ordering::Relaxed);
                    let start=Instant::now();
                    let rows=OrderRepository::list_orders(&db,rid,None,Some(0),PaginationQuery{page:Some(1),limit:Some(limit)}).await.unwrap();
                    samples.push(start.elapsed().as_secs_f64()*1000.0);
                    counts.push(counter.0.load(Ordering::Relaxed)-before);
                    assert_eq!(rows.total,n);
                    assert_eq!(rows.items.len(),limit as usize);
                    for row in &rows.items {assert_eq!(row.items.len(),3);assert_eq!(row.order.total_amount_paise,31500);}
                    bytes=serde_json::to_vec(&rows).unwrap().len();
                }
                samples.sort_by(f64::total_cmp);
                let pct=|f:f64|samples[(samples.len() as f64*f).ceil() as usize-1];
                cases.push(json!({"limit":limit,"samples":samples.len(),"p50_ms":pct(0.5),"p95_ms":pct(0.95),"p99_ms":pct(0.99),"sql_statements":counts,"response_bytes":bytes}));
            }
            let plan:Value=sqlx::query_scalar("EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON) SELECT id FROM orders WHERE restaurant_id=$1 ORDER BY created_at DESC LIMIT 100")
                .bind(rid).fetch_one(&db).await.unwrap();
            results.push(json!({"orders":n,"cases":cases,"representative_order_plan":plan}));
        }
        // Minimal heartbeat fixture for the real status handler; never used as a replacement app schema.
        sqlx::query("CREATE TABLE IF NOT EXISTS restaurant_heartbeats(restaurant_id uuid PRIMARY KEY,is_online boolean,last_seen_at timestamptz)")
            .execute(&db).await.unwrap();
        db.close().await;
        results
    });
    for subscribers in [1, 10, 100] {
        // Fresh runtime per cohort: drops lingering tasks between observations, avoiding cross-case contamination.
        let stream_result=runtime().block_on(async {
            let db=pool(options.clone()).await;
            let rid=Uuid::new_v4();
            sqlx::query("INSERT INTO restaurant_heartbeats VALUES($1,true,now())").bind(rid).execute(&db).await.unwrap();
            let app=Router::new().route("/status",get(stream_public_restaurant_status)).with_state(db.clone());
            let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr=listener.local_addr().unwrap();
            let server=tokio::spawn(async move {axum::serve(listener,app).await.unwrap()});
            let client=reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
            let mut responses=Vec::new();
            for _ in 0..subscribers {
                let mut response=client.get(format!("http://{addr}/status?rid={rid}")).send().await.unwrap();
                assert_eq!(response.status(),200);
                let first=response.chunk().await.unwrap().unwrap();
                assert!(String::from_utf8_lossy(&first).contains("ONLINE"));
                responses.push(response);
            }
            let start=counter.0.load(Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(6)).await;
            let active=counter.0.load(Ordering::Relaxed)-start;
            drop(responses);
            drop(client);
            tokio::time::sleep(Duration::from_millis(200)).await;
            let start=counter.0.load(Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(6)).await;
            let disconnected=counter.0.load(Ordering::Relaxed)-start;
            server.abort();
            json!({"subscribers":subscribers,"window_seconds":6,"sql_during_connected_window":active,
                "sql_after_disconnect":disconnected,"note":"observation, not an assertion that the existing abandoned-task behavior must persist"})
        });
        results.push(json!({"status_stream":stream_result}));
    }
    std::fs::write(output.join("postgres-baseline.json"),serde_json::to_vec_pretty(&json!({
        "profile":if cfg!(debug_assertions){"debug"}else{"release"},"results":results,
        "scope":"PostgreSQL repository reads plus loopback real SSE handler; synthetic data only"
    })).unwrap()).unwrap();
}
