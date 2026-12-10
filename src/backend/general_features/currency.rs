use serde::Deserialize;
use anyhow::{Result, anyhow};
use regex::Regex;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(Deserialize, Debug)]
pub struct CurrencyOuput {
    pub _from: String,
    pub _to: String,
    pub price: f64,
}

#[derive(Deserialize)]
struct ApiResponse {
    // open.er-api.com only; other sources answer with just `rates`
    result: Option<String>,
    rates: HashMap<String, f64>,
}

const CACHE_TTL: Duration = Duration::from_secs(60 * 60);
type Rates = HashMap<String, f64>;
// Rates per base currency, so typing doesn't refetch on every keystroke.
static RATES: LazyLock<Mutex<HashMap<String, (Instant, Rates)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// "<amount> <CODE> to <CODE>" with 3-letter codes (any case) → (amount, FROM, TO).
pub fn parse_query(input: &str) -> Option<(f64, String, String)> {
    let re = Regex::new(r"(?i)^\s*(\d+(?:\.\d+)?)\s+([a-z]{3})\s+to\s+([a-z]{3})\s*$").unwrap();
    let caps = re.captures(input)?;
    Some((caps[1].parse().ok()?, caps[2].to_uppercase(), caps[3].to_uppercase()))
}

pub fn format_result(to: &str, price: f64) -> String {
    format!("{price:.2} {to}")
}

const RATES_URL: &str = "https://open.er-api.com/v6/latest/{base}";

fn fetch_rates(url: &str, base: &str) -> Result<Rates> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    let data: ApiResponse = client
        .get(url.replace("{base}", base))
        .send()?
        .error_for_status()?
        .json()?;
    if data.result.is_some_and(|r| r != "success") {
        return Err(anyhow!("Currency API error"));
    }
    Ok(data.rates)
}

// `fallback_url` is the user's `currency_fallback_url`; empty = no second request.
fn fetch_with_fallback(url: &str, fallback_url: &str, base: &str) -> Result<Rates> {
    fetch_rates(url, base).or_else(|err| {
        if fallback_url.is_empty() { Err(err) } else { fetch_rates(fallback_url, base) }
    })
}

pub fn convert(_from: &str, _to: &str, amount: f64, fallback_url: &str) -> Result<CurrencyOuput> {
    let _from = _from.to_uppercase();
    let _to = _to.to_uppercase();
    // Held across the fetch: concurrent keystrokes wait for one request
    // instead of each firing their own.
    let mut cache = RATES.lock().unwrap();
    if !cache.get(&_from).is_some_and(|(at, _)| at.elapsed() < CACHE_TTL) {
        let rates = fetch_with_fallback(RATES_URL, fallback_url, &_from)?;
        cache.insert(_from.clone(), (Instant::now(), rates));
    }
    let rate = cache[&_from].1
        .get(&_to)
        .ok_or_else(|| anyhow!("Currency {_to} not found"))?;
    let price = amount * rate;
    Ok(CurrencyOuput{_from: _from, _to: _to, price: price})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_only_three_letter_codes() {
        assert_eq!(parse_query("100 usd to EUR"), Some((100.0, "USD".into(), "EUR".into())));
        assert_eq!(parse_query("1.5 USD TO eur"), Some((1.5, "USD".into(), "EUR".into())));
        // mid-typing / not a currency code
        assert_eq!(parse_query("100 usd to eu"), None);
        assert_eq!(parse_query("5 apps to install"), None);
    }

    // Serves one 200 response with `body`, returns a "{base}" URL for it.
    fn serve_once(body: &'static str) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest?base={{base}}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let n = conn.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).starts_with("GET /latest?base=USD "));
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        url
    }

    #[test]
    fn fallback_url_is_used_only_when_set() {
        let down = "http://127.0.0.1:9/{base}";
        assert!(fetch_with_fallback(down, "", "USD").is_err());

        let fallback = serve_once(r#"{"base": "USD", "rates": {"EUR": 0.5}}"#);
        assert_eq!(fetch_with_fallback(down, &fallback, "USD").unwrap()["EUR"], 0.5);

        // an error body from the first source also falls through
        let error = serve_once(r#"{"result": "error", "rates": {}}"#);
        let fallback = serve_once(r#"{"rates": {"EUR": 0.5}}"#);
        assert_eq!(fetch_with_fallback(&error, &fallback, "USD").unwrap()["EUR"], 0.5);
    }

    #[test]
    fn output_format() {
        assert_eq!(format_result("EUR", 92.3149), "92.31 EUR");
    }
}
