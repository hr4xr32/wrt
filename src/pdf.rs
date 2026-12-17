//! Zero-dependency PDF 1.4 invoice & closing act generator for legal entities and platform billing.
use super::*;

fn pdf_escape(input: &str) -> String {
    let ascii = deunicode::deunicode(input);
    let mut out = String::with_capacity(ascii.len());
    for ch in ascii.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\r' | '\n' | '\t' => out.push(' '),
            c if c.is_ascii() && (c as u32) >= 32 => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

/// Build a valid single-page PDF 1.4 binary for an invoice / closing act.
pub(super) fn render_invoice_pdf(invoice: &Data, site_name: &str) -> Vec<u8> {
    let id = invoice.text("id");
    let created = invoice.text("at");
    let payer = if !invoice.text("company_name").is_empty() {
        invoice.text("company_name")
    } else {
        invoice.text("user_name")
    };
    let product = invoice.text("product");
    let amount = invoice["amount"].as_i64().unwrap_or(0);
    let base_amount = invoice["base_amount"].as_i64().unwrap_or(amount);
    let discount = invoice["discount"].as_i64().unwrap_or(0);
    let state = invoice.text("state");
    let provider = invoice.text("provider");
    let months = invoice["months"].as_i64().unwrap_or(0);

    let lines = vec![
        format!("{} - SCHET NA OPLATU / AKT VYPOLNENNYKH RABOT", site_name),
        format!("Document ID: {}", id),
        format!("Date: {}", created),
        "---------------------------------------------------------------------".to_string(),
        format!("Supplier: {} Marketplace Platform", site_name),
        format!("Customer: {}", payer),
        format!("Payment Gateway: {}", provider),
        format!("Status: {}", state.to_uppercase()),
        "---------------------------------------------------------------------".to_string(),
        format!(
            "Item: Platform service / subscription ({}{})",
            product,
            if months > 0 {
                format!(", {} mo.", months)
            } else {
                String::new()
            }
        ),
        format!("Base Amount: {} RUB", base_amount),
        format!("Discount: {} RUB", discount),
        format!("TOTAL DUE / PAID: {} RUB (VAT not applicable)", amount),
        "---------------------------------------------------------------------".to_string(),
        "Closing Act: Services rendered in full. Customer has no claims.".to_string(),
        "Generated automatically by TAKT CMS billing subsystem.".to_string(),
    ];

    let mut stream = String::from("BT\n/F1 14 Tf\n50 770 Td\n");
    for (idx, line) in lines.iter().enumerate() {
        if idx == 1 {
            stream.push_str("/F1 11 Tf\n0 -24 Td\n");
        } else if idx > 1 {
            stream.push_str("0 -18 Td\n");
        }
        stream.push_str(&format!("({}) Tj\n", pdf_escape(line)));
    }
    stream.push_str("ET\n");

    let objects = vec![
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n".to_string(),
        "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
        format!(
            "5 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
            stream.len(),
            stream
        ),
    ];

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for obj in &objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj.as_bytes());
    }
    let xref_pos = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

/// Render a Russian UTF-8 print-ready HTML invoice & closing act document.
pub(super) fn render_invoice_html(invoice: &Data, site_name: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let id = esc(invoice.text("id"));
    let created = esc(invoice.text("at"));
    let payer = esc(if !invoice.text("company_name").is_empty() {
        invoice.text("company_name")
    } else {
        invoice.text("user_name")
    });
    let product = esc(invoice.text("product"));
    let amount = invoice["amount"].as_i64().unwrap_or(0);
    let base_amount = invoice["base_amount"].as_i64().unwrap_or(amount);
    let discount = invoice["discount"].as_i64().unwrap_or(0);
    let state = esc(invoice.text("state"));
    let site = esc(site_name);
    format!(
        r#"<!DOCTYPE html><html lang="ru"><head><meta charset="utf-8"><title>Счёт и акт № {id} · {site}</title>
<style>body{{font:14px/1.6 Manrope,Arial,sans-serif;max-width:760px;margin:32px auto;padding:0 16px;color:#15191e}}
table{{width:100%;border-collapse:collapse;margin:18px 0}}th,td{{border:1px solid #d0d7de;padding:10px;text-align:left}}
.head{{display:flex;justify-content:space-between;align-items:center;border-bottom:2px solid #15191e;padding-bottom:12px}}
.total{{font-size:18px;font-weight:800;text-align:right}}@media print{{.noprint{{display:none}}}}</style></head>
<body><div class="head"><div><h1>{site}</h1><small>Счёт на оплату и акт оказанных услуг</small></div><button class="noprint" onclick="window.print()">Печать / PDF</button></div>
<p><b>Документ №:</b> {id}<br><b>Дата:</b> {created}<br><b>Плательщик:</b> {payer}<br><b>Статус:</b> {state}</p>
<table><thead><tr><th>Наименование услуги</th><th>Базовая цена</th><th>Скидка</th><th>Итого к оплате</th></tr></thead>
<tbody><tr><td>Услуга / тариф площадки ({product})</td><td>{base_amount} ₽</td><td>{discount} ₽</td><td><b>{amount} ₽</b></td></tr></tbody></table>
<p class="total">Итого: {amount} ₽ (без НДС)</p>
<p>Услуги оказаны в полном объёме и в срок. Стороны претензий друг к другу не имеют.</p>
<p class="noprint"><a href="/invoice/{id}/pdf">Скачать PDF-файл</a></p></body></html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_pdf_invoice() {
        let invoice = json!({
            "id": "11111111-2222-3333-4444-555555555555",
            "at": "2026-12-17T12:00:00Z",
            "company_name": "Атлас Моторс",
            "product": "business",
            "amount": 5990,
            "base_amount": 5990,
            "discount": 0,
            "state": "paid",
            "provider": "demo",
            "months": 1
        });
        let bytes = render_invoice_pdf(&invoice, "ТАКТ");
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Atlas Motors"));
        assert!(text.contains("5990 RUB"));
    }
}
