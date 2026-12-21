// Hardware / Thermal ESC/POS Receipt Printing Module

use axum::{http::StatusCode, Json};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tracing::{error, info};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PrinterInfo {
    pub name: String,
    pub is_default: bool,
    pub port_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PrintEscposRequest {
    pub target: Option<String>,           // "WINDOWS" | "NETWORK"
    pub printer_name: Option<String>,     // Windows printer name or None for default
    pub network_address: Option<String>,  // e.g. "192.168.1.100:9100"
    pub raw_bytes: Option<Vec<u8>>,       // Raw binary bytes array
    pub raw_bytes_base64: Option<String>, // Or Base64 encoded ESC/POS string
}

#[derive(Debug, Serialize)]
pub struct PrintResponse {
    pub success: bool,
    pub message: String,
    pub bytes_written: usize,
}

#[cfg(target_os = "windows")]
#[link(name = "winspool")]
extern "system" {
    fn OpenPrinterA(
        p_printer_name: *const u8,
        ph_printer: *mut *mut std::ffi::c_void,
        p_default: *const std::ffi::c_void,
    ) -> i32;
    fn ClosePrinter(h_printer: *mut std::ffi::c_void) -> i32;
    fn StartDocPrinterA(
        h_printer: *mut std::ffi::c_void,
        level: u32,
        p_doc_info: *const DocInfo1A,
    ) -> u32;
    fn EndDocPrinter(h_printer: *mut std::ffi::c_void) -> i32;
    fn StartPagePrinter(h_printer: *mut std::ffi::c_void) -> i32;
    fn EndPagePrinter(h_printer: *mut std::ffi::c_void) -> i32;
    fn WritePrinter(
        h_printer: *mut std::ffi::c_void,
        p_buf: *const u8,
        cb_buf: u32,
        pc_written: *mut u32,
    ) -> i32;
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct DocInfo1A {
    p_doc_name: *const u8,
    p_output_file: *const u8,
    p_datatype: *const u8,
}

/// Print raw bytes to a Windows printer spooler via winspool RAW datatype
#[cfg(target_os = "windows")]
pub fn print_raw_windows(printer_name: &str, data: &[u8]) -> Result<usize, String> {
    let name_c = std::ffi::CString::new(printer_name).map_err(|e| e.to_string())?;
    let doc_name_c = std::ffi::CString::new("Thermal ESC/POS Receipt").unwrap();
    let raw_c = std::ffi::CString::new("RAW").unwrap();

    let mut h_printer: *mut std::ffi::c_void = std::ptr::null_mut();
    unsafe {
        if OpenPrinterA(
            name_c.as_ptr() as *const u8,
            &mut h_printer,
            std::ptr::null(),
        ) == 0
        {
            return Err(format!("Could not open printer '{}'", printer_name));
        }

        let doc_info = DocInfo1A {
            p_doc_name: doc_name_c.as_ptr() as *const u8,
            p_output_file: std::ptr::null(),
            p_datatype: raw_c.as_ptr() as *const u8,
        };

        let job_id = StartDocPrinterA(h_printer, 1, &doc_info);
        if job_id == 0 {
            ClosePrinter(h_printer);
            return Err("Failed to start document on printer spooler".to_string());
        }

        if StartPagePrinter(h_printer) == 0 {
            EndDocPrinter(h_printer);
            ClosePrinter(h_printer);
            return Err("Failed to start page on printer spooler".to_string());
        }

        let mut written: u32 = 0;
        let res = WritePrinter(h_printer, data.as_ptr(), data.len() as u32, &mut written);

        EndPagePrinter(h_printer);
        EndDocPrinter(h_printer);
        ClosePrinter(h_printer);

        if res == 0 {
            return Err("Failed to write raw bytes to printer spooler".to_string());
        }

        Ok(written as usize)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn print_raw_windows(_printer_name: &str, _data: &[u8]) -> Result<usize, String> {
    Err("Windows raw printer printing is only supported on Windows OS".to_string())
}

/// Print raw bytes to a Network ESC/POS thermal printer via TCP socket (port 9100)
pub fn print_raw_network(address: &str, data: &[u8]) -> Result<usize, String> {
    use std::io::Write;
    use std::net::{TcpStream, ToSocketAddrs};

    let target = if !address.contains(':') {
        format!("{}:9100", address)
    } else {
        address.to_string()
    };

    let socket_addr = target
        .to_socket_addrs()
        .map_err(|e| format!("Invalid network printer address '{}': {}", target, e))?
        .next()
        .ok_or_else(|| format!("Could not resolve address '{}'", target))?;

    let mut stream =
        TcpStream::connect_timeout(&socket_addr, Duration::from_secs(3)).map_err(|e| {
            format!(
                "Connection to network printer '{}' timed out: {}",
                target, e
            )
        })?;

    stream
        .write_all(data)
        .map_err(|e| format!("Failed to send data to printer: {}", e))?;

    stream
        .flush()
        .map_err(|e| format!("Failed to flush printer socket: {}", e))?;

    Ok(data.len())
}

/// List printers installed on the Windows system using PowerShell / WMI
pub async fn list_system_printers() -> Vec<PrinterInfo> {
    #[cfg(target_os = "windows")]
    {
        let output = tokio::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-CimInstance Win32_Printer | Select-Object Name, Default, PortName | ConvertTo-Json -Compress",
            ])
            .output()
            .await;

        if let Ok(out) = output {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(text.trim()) {
                if let Some(arr) = val.as_array() {
                    return arr
                        .iter()
                        .filter_map(|item| {
                            let name = item.get("Name")?.as_str()?.to_string();
                            let is_default = item
                                .get("Default")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let port_name = item
                                .get("PortName")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            Some(PrinterInfo {
                                name,
                                is_default,
                                port_name,
                            })
                        })
                        .collect();
                } else if let Some(obj) = val.as_object() {
                    if let Some(name) = obj.get("Name").and_then(|v| v.as_str()) {
                        let is_default = obj
                            .get("Default")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let port_name = obj
                            .get("PortName")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        return vec![PrinterInfo {
                            name: name.to_string(),
                            is_default,
                            port_name,
                        }];
                    }
                }
            }
        }
    }

    vec![]
}

// Axum Route Handlers

pub async fn list_printers_route(_staff: crate::auth::TenantContext) -> Json<Vec<PrinterInfo>> {
    let printers = list_system_printers().await;
    Json(printers)
}

pub async fn print_escpos_route(
    _staff: crate::auth::TenantContext,
    Json(payload): Json<PrintEscposRequest>,
) -> Result<Json<PrintResponse>, (StatusCode, Json<serde_json::Value>)> {
    print_request(payload).await
}

pub(crate) async fn print_request(
    payload: PrintEscposRequest,
) -> Result<Json<PrintResponse>, (StatusCode, Json<serde_json::Value>)> {
    let bytes = if let Some(raw) = payload.raw_bytes {
        raw
    } else if let Some(b64) = payload.raw_bytes_base64 {
        // Fallback or simple base64
        // In case base64 string is passed, try standard decode
        match base64_decode_simple(&b64) {
            Ok(b) => b,
            Err(e) => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": format!("Invalid base64: {}", e) })),
                ))
            }
        }
    } else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({ "error": "No print data provided (raw_bytes or raw_bytes_base64 required)" }),
            ),
        ));
    };

    if bytes.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Print data is empty" })),
        ));
    }

    let target = payload
        .target
        .unwrap_or_else(|| "WINDOWS".to_string())
        .to_uppercase();

    match print_raw_bytes(
        &target,
        payload.printer_name.as_deref(),
        payload.network_address.as_deref(),
        &bytes,
    )
    .await
    {
        Ok(written) => Ok(Json(PrintResponse {
            success: true,
            message: format!("Successfully printed {} bytes ({})", written, target),
            bytes_written: written,
        })),
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )),
    }
}

pub async fn print_raw_bytes(
    target: &str,
    printer_name: Option<&str>,
    network_address: Option<&str>,
    bytes: &[u8],
) -> Result<usize, String> {
    if bytes.is_empty() {
        return Err("Print data is empty".to_string());
    }
    let normalized = target.trim().to_uppercase();
    if normalized == "NETWORK" {
        let addr = network_address
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("127.0.0.1:9100");
        match print_raw_network(addr, bytes) {
            Ok(written) => {
                info!(
                    "Printed {} ESC/POS bytes to network printer {}",
                    written, addr
                );
                Ok(written)
            }
            Err(e) => {
                error!("Network printer error: {}", e);
                Err(e)
            }
        }
    } else {
        let resolved_name =
            if let Some(name) = printer_name.map(str::trim).filter(|s| !s.is_empty()) {
                name.to_string()
            } else {
                let list = list_system_printers().await;
                list.into_iter()
                    .find(|p| p.is_default)
                    .map(|p| p.name)
                    .unwrap_or_else(|| "POS-80".to_string())
            };

        match print_raw_windows(&resolved_name, bytes) {
            Ok(written) => {
                info!(
                    "Printed {} ESC/POS bytes to Windows printer {}",
                    written, resolved_name
                );
                Ok(written)
            }
            Err(e) => {
                error!("Windows printer error: {}", e);
                Err(e)
            }
        }
    }
}

pub(crate) fn base64_decode_simple(input: &str) -> Result<Vec<u8>, String> {
    // Simple stdlib base64 decoder
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;

    for &b in input.as_bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match TABLE.iter().position(|&x| x == b) {
            Some(idx) => idx as u32,
            None => return Err(format!("Invalid character '{}' in base64", b as char)),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }

    Ok(out)
}

pub(crate) fn base64_encode_simple(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaperWidth {
    Mm58,
    Mm80,
}

impl PaperWidth {
    pub fn from_mm(mm: i64) -> Self {
        if mm == 58 {
            Self::Mm58
        } else {
            Self::Mm80
        }
    }

    pub fn columns(self) -> usize {
        match self {
            Self::Mm58 => 32,
            Self::Mm80 => 48,
        }
    }

    pub fn mm(self) -> i64 {
        match self {
            Self::Mm58 => 58,
            Self::Mm80 => 80,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KotLineItem {
    pub name: String,
    pub quantity: i64,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KotPrintData {
    pub restaurant_name: String,
    pub order_number: String,
    pub round_label: String,
    pub table_number: Option<String>,
    pub order_type: String,
    pub waiter_name: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub items: Vec<KotLineItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvoiceLineItem {
    pub name: String,
    pub quantity: i64,
    pub unit_price_paise: i64,
    pub total_paise: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvoicePrintData {
    pub restaurant_name: String,
    pub address: Option<String>,
    pub gstin: Option<String>,
    pub fssai_license: Option<String>,
    pub order_number: String,
    pub table_number: Option<String>,
    pub order_type: String,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub date: String,
    pub items: Vec<InvoiceLineItem>,
    pub subtotal_paise: i64,
    pub discount_paise: i64,
    pub tax_paise: i64,
    pub service_charge_paise: i64,
    pub round_off_paise: i64,
    pub final_amount_paise: i64,
    pub payment_method: String,
    pub payment_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplitReceiptPrintData {
    pub restaurant_name: String,
    pub split_label: String,
    pub order_number: String,
    pub table_number: Option<String>,
    pub date: String,
    pub items: Vec<InvoiceLineItem>,
    pub subtotal_paise: i64,
    pub discount_paise: i64,
    pub tax_paise: i64,
    pub round_off_paise: i64,
    pub share_total_paise: i64,
    pub payment_method: String,
    pub payment_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundReceiptPrintData {
    pub restaurant_name: String,
    pub refund_id: String,
    pub order_number: String,
    pub table_number: Option<String>,
    pub date: String,
    pub reason: String,
    pub processed_by: Option<String>,
    pub original_total_paise: Option<i64>,
    pub refund_amount_paise: i64,
    pub refund_method: String,
    pub status: String,
}

struct EscPosBuilder {
    buf: Vec<u8>,
    cols: usize,
}

impl EscPosBuilder {
    fn new(width: PaperWidth) -> Self {
        let mut b = Self {
            buf: Vec::with_capacity(1024),
            cols: width.columns(),
        };
        b.buf.extend_from_slice(&[0x1B, 0x40]); // ESC @ Initialize
        b
    }

    fn align(&mut self, mode: u8) {
        self.buf.extend_from_slice(&[0x1B, 0x61, mode]); // 0=left, 1=center, 2=right
    }

    fn bold(&mut self, on: bool) {
        self.buf.extend_from_slice(&[0x1B, 0x45, u8::from(on)]);
    }

    fn double_size(&mut self, on: bool) {
        self.buf
            .extend_from_slice(&[0x1D, 0x21, if on { 0x11 } else { 0x00 }]);
    }

    fn line(&mut self, text: &str) {
        for wrapped in wrap_text(text, self.cols) {
            self.buf.extend_from_slice(wrapped.as_bytes());
            self.buf.push(b'\n');
        }
    }

    fn hr(&mut self) {
        let dash = "-".repeat(self.cols);
        self.buf.extend_from_slice(dash.as_bytes());
        self.buf.push(b'\n');
    }

    fn kv(&mut self, left: &str, right: &str) {
        let line = format_columns(left, right, self.cols);
        self.buf.extend_from_slice(line.as_bytes());
        self.buf.push(b'\n');
    }

    fn cut(mut self) -> Vec<u8> {
        self.buf.extend_from_slice(b"\n\n\n");
        self.buf.extend_from_slice(&[0x1D, 0x56, 66, 0]); // GS V 66 0 Partial cut
        self.buf
    }
}

fn wrap_text(text: &str, max_cols: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let mut current = String::new();
        for word in raw_line.split_whitespace() {
            if current.is_empty() {
                if word.len() <= max_cols {
                    current.push_str(word);
                } else {
                    for chunk in word.as_bytes().chunks(max_cols) {
                        lines.push(String::from_utf8_lossy(chunk).to_string());
                    }
                }
            } else if current.len() + 1 + word.len() <= max_cols {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(std::mem::take(&mut current));
                if word.len() <= max_cols {
                    current.push_str(word);
                } else {
                    for chunk in word.as_bytes().chunks(max_cols) {
                        lines.push(String::from_utf8_lossy(chunk).to_string());
                    }
                }
            }
        }
        if !current.is_empty() || raw_line.trim().is_empty() {
            lines.push(current);
        }
    }
    lines
}

fn format_columns(left: &str, right: &str, cols: usize) -> String {
    let r_len = right.chars().count();
    if r_len >= cols {
        return right.chars().take(cols).collect();
    }
    let max_left = cols.saturating_sub(r_len + 1);
    let l_trimmed: String = left.chars().take(max_left).collect();
    let l_len = l_trimmed.chars().count();
    let spaces = cols.saturating_sub(l_len + r_len).max(1);
    format!("{}{}{}", l_trimmed, " ".repeat(spaces), right)
}

fn fmt_paise(paise: i64) -> String {
    let sign = if paise < 0 { "-" } else { "" };
    let abs = paise.abs();
    format!("{}Rs.{}.{:02}", sign, abs / 100, abs % 100)
}

fn write_invoice_items(b: &mut EscPosBuilder, items: &[InvoiceLineItem]) {
    b.bold(true);
    b.kv("Item x Qty", "Amount");
    b.bold(false);
    b.hr();
    for item in items {
        let amt = fmt_paise(item.total_paise);
        let label = format!("{} x{}", item.name, item.quantity);
        if label.chars().count() + amt.chars().count() < b.cols {
            b.kv(&label, &amt);
        } else {
            b.line(&item.name);
            b.kv(
                &format!("  {} x {}", item.quantity, fmt_paise(item.unit_price_paise)),
                &amt,
            );
        }
    }
    b.hr();
}

pub fn format_round_kot(width: PaperWidth, data: &KotPrintData) -> Vec<u8> {
    let mut b = EscPosBuilder::new(width);
    b.align(1);
    b.bold(true);
    b.double_size(true);
    b.line("KITCHEN KOT");
    b.double_size(false);
    b.line(&data.restaurant_name);
    b.bold(false);
    b.align(0);
    b.hr();
    b.kv("Order:", &data.order_number);
    b.kv("Round:", &data.round_label);
    if let Some(ref tbl) = data.table_number {
        b.bold(true);
        b.kv("Table:", tbl);
        b.bold(false);
    }
    b.kv("Type:", &data.order_type);
    if let Some(ref w) = data.waiter_name {
        b.kv("Staff:", w);
    }
    b.kv("Time:", &data.created_at);
    b.hr();
    b.bold(true);
    for item in &data.items {
        b.line(&format!("{}x {}", item.quantity, item.name));
        if let Some(ref note) = item.notes {
            if !note.trim().is_empty() {
                b.bold(false);
                b.line(&format!("   * {}", note.trim()));
                b.bold(true);
            }
        }
    }
    b.bold(false);
    if let Some(ref notes) = data.notes {
        if !notes.trim().is_empty() {
            b.hr();
            b.line(&format!("Note: {}", notes.trim()));
        }
    }
    b.hr();
    b.cut()
}

pub fn format_consolidated_invoice(width: PaperWidth, data: &InvoicePrintData) -> Vec<u8> {
    let mut b = EscPosBuilder::new(width);
    b.align(1);
    b.bold(true);
    b.line(&data.restaurant_name);
    b.bold(false);
    if let Some(ref addr) = data.address {
        if !addr.trim().is_empty() {
            b.line(addr.trim());
        }
    }
    if let Some(ref gst) = data.gstin {
        if !gst.trim().is_empty() {
            b.line(&format!("GSTIN: {}", gst.trim()));
        }
    }
    if let Some(ref fssai) = data.fssai_license {
        if !fssai.trim().is_empty() {
            b.line(&format!("FSSAI: {}", fssai.trim()));
        }
    }
    b.bold(true);
    b.line("TAX INVOICE");
    b.bold(false);
    b.align(0);
    b.hr();
    b.kv("Invoice:", &data.order_number);
    b.kv("Date:", &data.date);
    if let Some(ref tbl) = data.table_number {
        b.kv("Table:", tbl);
    }
    b.kv("Type:", &data.order_type);
    if let Some(ref cname) = data.customer_name {
        b.kv("Guest:", cname);
    }
    if let Some(ref cphone) = data.customer_phone {
        b.kv("Phone:", cphone);
    }
    b.hr();
    write_invoice_items(&mut b, &data.items);
    b.kv("Subtotal", &fmt_paise(data.subtotal_paise));
    if data.discount_paise > 0 {
        b.kv("Discount", &format!("-{}", fmt_paise(data.discount_paise)));
    }
    if data.tax_paise > 0 {
        b.kv("Tax (GST)", &fmt_paise(data.tax_paise));
    }
    if data.service_charge_paise > 0 {
        b.kv("Service Chg", &fmt_paise(data.service_charge_paise));
    }
    if data.round_off_paise != 0 {
        b.kv("Round Off", &fmt_paise(data.round_off_paise));
    }
    b.hr();
    b.bold(true);
    b.kv("GRAND TOTAL", &fmt_paise(data.final_amount_paise));
    b.bold(false);
    b.kv(
        "Payment:",
        &format!("{} ({})", data.payment_method, data.payment_status),
    );
    b.hr();
    b.align(1);
    b.line("Thank you! Visit again.");
    b.cut()
}

pub fn format_split_receipt(width: PaperWidth, data: &SplitReceiptPrintData) -> Vec<u8> {
    let mut b = EscPosBuilder::new(width);
    b.align(1);
    b.bold(true);
    b.line(&data.restaurant_name);
    b.line("SPLIT RECEIPT");
    b.line(&data.split_label);
    b.bold(false);
    b.align(0);
    b.hr();
    b.kv("Order:", &data.order_number);
    if let Some(ref tbl) = data.table_number {
        b.kv("Table:", tbl);
    }
    b.kv("Date:", &data.date);
    b.hr();
    if !data.items.is_empty() {
        write_invoice_items(&mut b, &data.items);
    }
    b.kv("Share Subtotal", &fmt_paise(data.subtotal_paise));
    if data.discount_paise > 0 {
        b.kv(
            "Share Discount",
            &format!("-{}", fmt_paise(data.discount_paise)),
        );
    }
    if data.tax_paise > 0 {
        b.kv("Share Tax", &fmt_paise(data.tax_paise));
    }
    if data.round_off_paise != 0 {
        b.kv("Round Off", &fmt_paise(data.round_off_paise));
    }
    b.hr();
    b.bold(true);
    b.kv("SHARE TOTAL", &fmt_paise(data.share_total_paise));
    b.bold(false);
    b.kv(
        "Payment:",
        &format!("{} ({})", data.payment_method, data.payment_status),
    );
    b.hr();
    b.align(1);
    b.line("Thank you!");
    b.cut()
}

pub fn format_refund_receipt(width: PaperWidth, data: &RefundReceiptPrintData) -> Vec<u8> {
    let mut b = EscPosBuilder::new(width);
    b.align(1);
    b.bold(true);
    b.line(&data.restaurant_name);
    b.line("REFUND RECEIPT");
    b.bold(false);
    b.align(0);
    b.hr();
    b.kv("Refund Ref:", &data.refund_id);
    b.kv("Order:", &data.order_number);
    if let Some(ref tbl) = data.table_number {
        b.kv("Table:", tbl);
    }
    b.kv("Date:", &data.date);
    if let Some(ref staff) = data.processed_by {
        b.kv("Processed By:", staff);
    }
    b.hr();
    if let Some(orig) = data.original_total_paise {
        b.kv("Original Bill", &fmt_paise(orig));
    }
    b.bold(true);
    b.kv("REFUND AMOUNT", &fmt_paise(data.refund_amount_paise));
    b.bold(false);
    b.kv("Method:", &data.refund_method);
    b.kv("Status:", &data.status);
    b.hr();
    b.line(&format!("Reason: {}", data.reason));
    b.hr();
    b.cut()
}

pub fn format_test_receipt(
    width: PaperWidth,
    restaurant_name: &str,
    printer_label: &str,
) -> Vec<u8> {
    let mut b = EscPosBuilder::new(width);
    b.align(1);
    b.bold(true);
    b.line(restaurant_name);
    b.line("PRINTER TEST RECEIPT");
    b.bold(false);
    b.align(0);
    b.hr();
    b.kv(
        "Width:",
        &format!("{}mm ({} cols)", width.mm(), width.columns()),
    );
    b.kv("Printer:", printer_label);
    b.hr();
    b.align(1);
    b.line("ESC/POS connection verified.");
    b.cut()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printable_lines(bytes: &[u8]) -> Vec<String> {
        let mut stripped = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                0x1B => {
                    // ESC @ (2 bytes) or ESC a n / ESC E n (3 bytes)
                    if i + 1 < bytes.len() && bytes[i + 1] == 0x40 {
                        i += 2;
                    } else {
                        i += 3;
                    }
                }
                0x1D => {
                    // GS ! n (3 bytes) or GS V m n (4 bytes)
                    if i + 1 < bytes.len() && bytes[i + 1] == 0x56 {
                        i += 4;
                    } else {
                        i += 3;
                    }
                }
                b => {
                    stripped.push(b);
                    i += 1;
                }
            }
        }
        String::from_utf8_lossy(&stripped)
            .lines()
            .map(|l| l.to_string())
            .filter(|l| !l.trim().is_empty())
            .collect()
    }

    #[test]
    fn formats_58mm_and_80mm_escpos_layouts_within_column_budget() {
        let kot = KotPrintData {
            restaurant_name: "Spice Garden".into(),
            order_number: "ORD-1042".into(),
            round_label: "Round 2".into(),
            table_number: Some("T-04".into()),
            order_type: "DINE_IN".into(),
            waiter_name: Some("Ravi".into()),
            notes: Some("Less spicy".into()),
            created_at: "2026-12-21 15:30".into(),
            items: vec![KotLineItem {
                name: "Paneer Butter Masala".into(),
                quantity: 2,
                notes: Some("Extra butter".into()),
            }],
        };
        let invoice = InvoicePrintData {
            restaurant_name: "Spice Garden".into(),
            address: Some("12 MG Road".into()),
            gstin: Some("29ABCDE1234F1Z5".into()),
            fssai_license: None,
            order_number: "INV-1042".into(),
            table_number: Some("T-04".into()),
            order_type: "DINE_IN".into(),
            customer_name: Some("Anita".into()),
            customer_phone: Some("9876543210".into()),
            date: "2026-12-21 16:00".into(),
            items: vec![InvoiceLineItem {
                name: "Paneer Butter Masala".into(),
                quantity: 2,
                unit_price_paise: 32000,
                total_paise: 64000,
            }],
            subtotal_paise: 64000,
            discount_paise: 4000,
            tax_paise: 3000,
            service_charge_paise: 0,
            round_off_paise: 0,
            final_amount_paise: 63000,
            payment_method: "UPI".into(),
            payment_status: "PAID".into(),
        };
        let split = SplitReceiptPrintData {
            restaurant_name: "Spice Garden".into(),
            split_label: "Split 1 of 3".into(),
            order_number: "ORD-1042".into(),
            table_number: Some("T-04".into()),
            date: "2026-12-21 16:05".into(),
            items: vec![],
            subtotal_paise: 21000,
            discount_paise: 0,
            tax_paise: 1050,
            round_off_paise: 50,
            share_total_paise: 22100,
            payment_method: "CARD".into(),
            payment_status: "PAID".into(),
        };
        let refund = RefundReceiptPrintData {
            restaurant_name: "Spice Garden".into(),
            refund_id: "REF-99".into(),
            order_number: "ORD-1042".into(),
            table_number: Some("T-04".into()),
            date: "2026-12-21 16:15".into(),
            reason: "Cold dish".into(),
            processed_by: Some("Manager".into()),
            original_total_paise: Some(63000),
            refund_amount_paise: 32000,
            refund_method: "CASH".into(),
            status: "APPROVED".into(),
        };

        for width in [PaperWidth::Mm58, PaperWidth::Mm80] {
            let max_cols = width.columns();
            for bytes in [
                format_round_kot(width, &kot),
                format_consolidated_invoice(width, &invoice),
                format_split_receipt(width, &split),
                format_refund_receipt(width, &refund),
                format_test_receipt(width, "Spice Garden", "POS-80"),
            ] {
                assert!(bytes.starts_with(&[0x1B, 0x40])); // ESC @
                assert!(bytes.ends_with(&[0x1D, 0x56, 66, 0])); // GS V 66 0 cut
                for line in printable_lines(&bytes) {
                    assert!(
                        line.len() <= max_cols,
                        "Line '{}' exceeded {} cols for {:?}",
                        line,
                        max_cols,
                        width
                    );
                }
            }
        }
    }

    #[test]
    fn base64_roundtrip_matches() {
        let raw = vec![0x1B, 0x40, 0x48, 0x69, 0x0A, 0x1D, 0x56, 66, 0];
        let encoded = base64_encode_simple(&raw);
        let decoded = base64_decode_simple(&encoded).unwrap();
        assert_eq!(decoded, raw);
    }
}
