//! Die Welt für Karte und Kugel: Orte finden, Wetter, Wege, Flugzeuge, Flugbahnen, Satelliten, Raketen, Schiffe.
//!
//! Alles aus freien Quellen ohne Schlüssel (nur Schiffe brauchen einen kostenlosen aisstream-Schlüssel).
//! Jede Quelle hat eine reine `parse_…`-Funktion, damit sich das Lesen der Antworten ohne Internet testen lässt.
//! Grundsatz: Kommt nichts an, gibt es einen ehrlichen Fehler – nie erfundene Daten.

use crate::tools::nachrichten::{parse_wetter, Wetter};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Nova";

fn client(sekunden: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(sekunden)).user_agent(UA).build().expect("HTTP-Client")
}

async fn hole(url: &str, sekunden: u64) -> Result<String, String> {
    let r = client(sekunden).get(url).send().await.map_err(|_| "nicht erreichbar".to_string())?;
    if !r.status().is_success() {
        return Err(format!("Fehler {}", r.status().as_u16()));
    }
    r.text().await.map_err(|e| e.to_string())
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Zahl, egal ob die Quelle sie als Zahl oder als Text schickt.
fn zahl(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

// ---------- Orte ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Ort {
    pub name: String,
    /// Land; bei einem Land selbst gleich `name`
    pub land: String,
    pub lat: f64,
    pub lon: f64,
    /// true = Straße/Haus/Sehenswürdigkeit (nah heranzoomen), false = Stadt/Region/Land
    pub genau: bool,
}

/// Antwort von Nominatim (OpenStreetMap), `format=jsonv2`.
pub fn parse_nominatim(body: &str) -> Option<Ort> {
    let v: Value = serde_json::from_str(body).ok()?;
    let e = v.as_array()?.first()?;
    let lat = zahl(&e["lat"])?;
    let lon = zahl(&e["lon"])?;
    let voll = e["display_name"].as_str().unwrap_or("");
    let teile: Vec<&str> = voll.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
    let name = e["name"].as_str().filter(|n| !n.is_empty()).or(teile.first().copied())?.to_string();
    let ist_land = e["addresstype"].as_str() == Some("country") || teile.len() == 1;
    let land = if ist_land { name.clone() } else { teile.last().copied().unwrap_or("").to_string() };
    let genau = e["place_rank"].as_i64().unwrap_or(0) >= 26;
    Some(Ort { name, land, lat, lon, genau })
}

/// Antwort der Ortssuche von open-meteo (Ersatz, wenn OpenStreetMap nicht antwortet).
pub fn parse_openmeteo_ort(body: &str) -> Option<Ort> {
    let v: Value = serde_json::from_str(body).ok()?;
    let e = v["results"].as_array()?.first()?;
    let name = e["name"].as_str()?.to_string();
    let land = e["country"].as_str().unwrap_or("").to_string();
    Some(Ort { name, land, lat: e["latitude"].as_f64()?, lon: e["longitude"].as_f64()?, genau: false })
}

pub async fn ort_finden(name: &str) -> Result<Ort, String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 160 {
        return Err("Welcher Ort?".into());
    }
    let osm = format!("https://nominatim.openstreetmap.org/search?format=jsonv2&limit=1&accept-language=de&q={}", enc(name));
    if let Some(o) = hole(&osm, 8).await.ok().and_then(|b| parse_nominatim(&b)) {
        return Ok(o);
    }
    let om = format!("https://geocoding-api.open-meteo.com/v1/search?count=1&language=de&name={}", enc(name));
    hole(&om, 8).await.ok().and_then(|b| parse_openmeteo_ort(&b)).ok_or_else(|| format!("„{name}“ habe ich nicht gefunden."))
}

// ---------- Wetter ----------

/// Wetter für einen beliebigen Ort (mit Koordinaten, damit die Kugel dorthin fährt).
pub async fn wetter_ort(ort: &str) -> Result<Wetter, String> {
    let o = ort_finden(ort).await?;
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,weather_code\
         &daily=temperature_2m_max,temperature_2m_min,weather_code&timezone=auto&forecast_days=4",
        o.lat, o.lon
    );
    let body = hole(&url, 10).await.map_err(|e| format!("Wetter für {}: {e}", o.name))?;
    let mut w = parse_wetter(&body);
    w.ort = if o.land.is_empty() || o.land == o.name { o.name } else { format!("{}, {}", o.name, o.land) };
    w.lat = o.lat;
    w.lon = o.lon;
    Ok(w)
}

/// Eine Wetterkarte: Region mit Ausschnitt und Städten.
struct Region {
    key: &'static str,
    titel: &'static str,
    /// West, Süd, Ost, Nord
    bbox: [f64; 4],
    /// Punkt im eigenen Land (Länge, Breite) – die Oberfläche hebt dieses Land hervor
    kern: [f64; 2],
    staedte: &'static [(&'static str, f64, f64)],
}

const REGIONEN: &[Region] = &[
    Region {
        key: "deutschland",
        titel: "Deutschland",
        bbox: [5.5, 47.2, 15.3, 55.1],
        kern: [10.0, 51.0],
        staedte: &[
            ("Hamburg", 53.55, 10.0), ("Kiel", 54.32, 10.14), ("Rostock", 54.09, 12.14), ("Bremen", 53.08, 8.8),
            ("Berlin", 52.52, 13.4), ("Hannover", 52.37, 9.73), ("Düsseldorf", 51.23, 6.78), ("Köln", 50.94, 6.96),
            ("Leipzig", 51.34, 12.37), ("Dresden", 51.05, 13.74), ("Erfurt", 50.98, 11.03), ("Frankfurt", 50.11, 8.68),
            ("Nürnberg", 49.45, 11.08), ("Saarbrücken", 49.24, 7.0), ("Stuttgart", 48.78, 9.18), ("Freiburg", 47.99, 7.85),
            ("München", 48.14, 11.58), ("Passau", 48.57, 13.46),
        ],
    },
    Region {
        key: "oesterreich",
        titel: "Österreich",
        bbox: [9.4, 46.3, 17.2, 49.1],
        kern: [14.1, 47.6],
        staedte: &[
            ("Wien", 48.21, 16.37), ("St. Pölten", 48.2, 15.63), ("Linz", 48.31, 14.29), ("Salzburg", 47.8, 13.04),
            ("Graz", 47.07, 15.44), ("Klagenfurt", 46.62, 14.31), ("Innsbruck", 47.27, 11.39), ("Bregenz", 47.5, 9.75),
            ("Lienz", 46.83, 12.77), ("Eisenstadt", 47.85, 16.52),
        ],
    },
    Region {
        key: "schweiz",
        titel: "Schweiz",
        bbox: [5.8, 45.7, 10.6, 47.9],
        kern: [8.2, 46.8],
        staedte: &[
            ("Zürich", 47.37, 8.54), ("Basel", 47.56, 7.59), ("Bern", 46.95, 7.45), ("Genf", 46.2, 6.14),
            ("Lausanne", 46.52, 6.63), ("Luzern", 47.05, 8.31), ("St. Gallen", 47.42, 9.37), ("Chur", 46.85, 9.53),
            ("Lugano", 46.0, 8.95), ("Sion", 46.23, 7.36),
        ],
    },
    Region {
        key: "italien",
        titel: "Italien",
        bbox: [6.5, 36.5, 18.7, 47.2],
        kern: [12.5, 42.8],
        staedte: &[
            ("Bozen", 46.5, 11.35), ("Mailand", 45.46, 9.19), ("Turin", 45.07, 7.69), ("Venedig", 45.44, 12.33),
            ("Bologna", 44.49, 11.34), ("Florenz", 43.77, 11.26), ("Rom", 41.9, 12.5), ("Pescara", 42.46, 14.21),
            ("Neapel", 40.85, 14.27), ("Bari", 41.12, 16.87), ("Cagliari", 39.22, 9.12), ("Palermo", 38.12, 13.36),
            ("Reggio Calabria", 38.11, 15.65),
        ],
    },
    Region {
        key: "suedtirol",
        titel: "Südtirol",
        bbox: [10.3, 46.2, 12.5, 47.1],
        kern: [11.4, 46.7],
        staedte: &[
            ("Bozen", 46.5, 11.35), ("Meran", 46.67, 11.16), ("Brixen", 46.72, 11.66), ("Bruneck", 46.8, 11.94),
            ("Sterzing", 46.9, 11.43), ("Schlanders", 46.63, 10.77), ("Toblach", 46.73, 12.22), ("Neumarkt", 46.32, 11.27),
            ("Sand in Taufers", 46.92, 11.95), ("Kastelruth", 46.57, 11.56),
        ],
    },
    Region {
        key: "europa",
        titel: "Europa",
        bbox: [-11.0, 35.0, 32.0, 61.5],
        kern: [10.0, 50.0],
        staedte: &[
            ("Lissabon", 38.72, -9.14), ("Madrid", 40.42, -3.7), ("Paris", 48.86, 2.35), ("London", 51.51, -0.13),
            ("Dublin", 53.35, -6.26), ("Amsterdam", 52.37, 4.9), ("Berlin", 52.52, 13.4), ("Kopenhagen", 55.68, 12.57),
            ("Oslo", 59.91, 10.75), ("Stockholm", 59.33, 18.07), ("Warschau", 52.23, 21.01), ("Prag", 50.08, 14.44),
            ("Wien", 48.21, 16.37), ("Rom", 41.9, 12.5), ("Athen", 37.98, 23.73), ("Budapest", 47.5, 19.04),
            ("Bukarest", 44.43, 26.1), ("Kiew", 50.45, 30.52), ("Istanbul", 41.01, 28.98),
        ],
    },
];

/// Sucht die Region zu einem gesprochenen Wort („bei uns“, „Italia“, „Germany“ …). Unbekannt = Deutschland.
fn region_fuer(text: &str) -> &'static Region {
    let t = text.to_lowercase();
    let key = if t.contains("südtirol") || t.contains("suedtirol") || t.contains("alto adige") || t.contains("bei uns") {
        "suedtirol"
    } else if t.contains("ital") {
        "italien"
    } else if t.contains("österreich") || t.contains("oesterreich") || t.contains("austria") {
        "oesterreich"
    } else if t.contains("schweiz") || t.contains("swiss") || t.contains("switzerland") {
        "schweiz"
    } else if t.contains("europa") || t.contains("europe") {
        "europa"
    } else {
        "deutschland"
    };
    REGIONEN.iter().find(|r| r.key == key).unwrap_or(&REGIONEN[0])
}

/// open-meteo mit mehreren Orten: Liste von Antworten (bei einem Ort ein einzelnes Objekt).
fn parse_wetter_karte(r: &Region, body: &str) -> Value {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let liste: Vec<Value> = match v {
        Value::Array(a) => a,
        Value::Object(_) => vec![v],
        _ => vec![],
    };
    let staedte: Vec<Value> = r
        .staedte
        .iter()
        .zip(liste.iter())
        .filter_map(|((name, lat, lon), w)| {
            let temp = w["current"]["temperature_2m"].as_f64()?;
            Some(json!({"name": name, "lat": lat, "lon": lon, "temp": temp, "code": w["current"]["weather_code"].as_i64().unwrap_or(0)}))
        })
        .collect();
    json!({"titel": r.titel, "region": r.key, "bbox": r.bbox, "kern": r.kern, "staedte": staedte})
}

pub async fn wetter_karte(region: &str) -> Result<Value, String> {
    let r = region_fuer(region);
    let lats: Vec<String> = r.staedte.iter().map(|s| format!("{:.2}", s.1)).collect();
    let lons: Vec<String> = r.staedte.iter().map(|s| format!("{:.2}", s.2)).collect();
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code&timezone=auto",
        lats.join(","),
        lons.join(",")
    );
    let body = hole(&url, 12).await.map_err(|e| format!("Wetter: {e}"))?;
    Ok(parse_wetter_karte(r, &body))
}

// ---------- Wege ----------

#[derive(Debug, Clone, Serialize)]
pub struct Weg {
    pub von: String,
    pub nach: String,
    /// auto, rad oder zu_fuss
    pub modus: String,
    pub km: f64,
    pub minuten: i64,
    /// Punkte [Breite, Länge] für die Linie auf der Karte
    pub linie: Vec<[f64; 2]>,
}

fn modus_von(m: &str) -> &'static str {
    let m = m.to_lowercase();
    if m.contains("fu") || m.contains("lauf") || m.contains("geh") || m == "walking" {
        "zu_fuss"
    } else if m.contains("rad") || m.contains("bike") || m.contains("bicycl") {
        "rad"
    } else {
        "auto"
    }
}

/// Antwort von OSRM: Strecke in Metern, Dauer in Sekunden, Linie als [Länge, Breite].
pub fn parse_osrm(body: &str) -> Option<(f64, i64, Vec<[f64; 2]>)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let r = v["routes"].as_array()?.first()?;
    let km = (r["distance"].as_f64()? / 100.0).round() / 10.0;
    let minuten = (r["duration"].as_f64()? / 60.0).round() as i64;
    let roh: Vec<[f64; 2]> = r["geometry"]["coordinates"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| Some([p[1].as_f64()?, p[0].as_f64()?])).collect())
        .unwrap_or_default();
    // Höchstens ~400 Punkte: reicht für die Linie und bleibt flott
    let schritt = (roh.len() / 400).max(1);
    let mut linie: Vec<[f64; 2]> = roh.iter().step_by(schritt).copied().collect();
    if let (Some(l), Some(e)) = (linie.last(), roh.last()) {
        if l != e {
            linie.push(*e);
        }
    }
    Some((km, minuten, linie))
}

pub async fn route(von: &str, nach: &str, modus: &str) -> Result<Weg, String> {
    let modus = modus_von(modus);
    let (a, b) = tokio::join!(ort_finden(von), ort_finden(nach));
    let (a, b) = (a?, b?);
    let basis = match modus {
        "zu_fuss" => "https://routing.openstreetmap.de/routed-foot/route/v1/driving",
        "rad" => "https://routing.openstreetmap.de/routed-bike/route/v1/driving",
        _ => "https://router.project-osrm.org/route/v1/driving",
    };
    let url = format!("{basis}/{:.5},{:.5};{:.5},{:.5}?overview=simplified&geometries=geojson", a.lon, a.lat, b.lon, b.lat);
    let body = hole(&url, 15).await.map_err(|e| format!("Wegberechnung: {e}"))?;
    let (km, minuten, linie) = parse_osrm(&body).ok_or_else(|| format!("Zwischen {} und {} finde ich keinen Weg.", a.name, b.name))?;
    Ok(Weg { von: a.name, nach: b.name, modus: modus.into(), km, minuten, linie })
}

// ---------- Flugzeuge ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Flugzeug {
    /// Rufzeichen (z. B. DLH4AB), sonst das Kennzeichen
    pub kennung: String,
    /// Flugzeugtyp, falls bekannt
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// Höhe in Fuß (0 = am Boden)
    pub hoehe: f64,
    /// Tempo in Knoten
    pub tempo: f64,
    /// Kurs in Grad
    pub kurs: f64,
    pub hex: String,
}

fn flugzeug_aus(a: &Value) -> Option<Flugzeug> {
    let lat = a["lat"].as_f64()?;
    let lon = a["lon"].as_f64()?;
    let ruf = a["flight"].as_str().unwrap_or("").trim();
    let kennung = if ruf.is_empty() { a["r"].as_str().unwrap_or("").trim() } else { ruf };
    Some(Flugzeug {
        kennung: kennung.to_string(),
        name: a["t"].as_str().unwrap_or("").to_string(),
        lat,
        lon,
        hoehe: a["alt_baro"].as_f64().unwrap_or(0.0),
        tempo: a["gs"].as_f64().unwrap_or(0.0),
        kurs: a["track"].as_f64().or_else(|| a["true_heading"].as_f64()).unwrap_or(0.0),
        hex: a["hex"].as_str().unwrap_or("").to_string(),
    })
}

pub fn parse_adsb(body: &str) -> Vec<Flugzeug> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    v["ac"].as_array().map(|a| a.iter().filter_map(flugzeug_aus).collect()).unwrap_or_default()
}

/// Flugzeuge im Umkreis (ADS-B, live).
pub async fn flugzeuge(lat: f64, lon: f64) -> Result<Vec<Flugzeug>, String> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err("Ungültiger Ort.".into());
    }
    let url = format!("https://api.adsb.lol/v2/lat/{lat:.4}/lon/{lon:.4}/dist/120");
    let body = hole(&url, 10).await.map_err(|e| format!("Flugdaten: {e}"))?;
    let mut l = parse_adsb(&body);
    // In der Luft zuerst, höchstens 150 (mehr sieht man nicht und es ruckelt)
    l.retain(|f| f.hoehe > 0.0);
    l.truncate(150);
    Ok(l)
}

#[derive(Debug, Clone, Serialize)]
pub struct Flugbahn {
    pub kennung: String,
    pub callsign: String,
    pub icao24: String,
    /// [Zeit (Unix), Breite, Länge, Höhe in Metern]
    pub punkte: Vec<[f64; 4]>,
    pub quelle: String,
    /// true = nur der aktuelle Punkt; die Oberfläche fragt weiter und die Bahn wächst mit
    pub live: bool,
}

/// OpenSky: `path` = [Zeit, Breite, Länge, Höhe (m), Kurs, am Boden].
pub fn parse_opensky_track(body: &str) -> Vec<[f64; 4]> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    v["path"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?, p[3].as_f64().unwrap_or(0.0).max(0.0)]))
                .collect()
        })
        .unwrap_or_default()
}

fn ist_hex(s: &str) -> bool {
    s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()) && s.chars().any(|c| c.is_ascii_digit())
}

/// „2026-12-28T14:30“, „28.12.2026 14:30“ … → Unix-Zeit.
pub fn zeit_lesen(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i64>() {
        return Some(n);
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp());
    }
    for f in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M", "%d.%m.%Y %H:%M"] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(s, f) {
            return d.and_local_timezone(chrono::Local).single().map(|x| x.timestamp());
        }
    }
    None
}

/// Die echte Bahn eines Flugs: Rufzeichen, Kennzeichen oder ICAO-Hex.
pub async fn flug_track(kennung: &str, zeit: Option<&str>) -> Result<Flugbahn, String> {
    let k: String = kennung.trim().to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    if k.len() < 3 || k.len() > 10 {
        return Err("Welcher Flug? Sag mir das Rufzeichen (z. B. DLH4AB) oder das Kennzeichen.".into());
    }
    // 1) Wer ist das? Rufzeichen (fliegt gerade) → Hex; sonst Kennzeichen → Hex
    let mut jetzt: Option<Flugzeug> = None;
    let mut hex = String::new();
    if ist_hex(&k) {
        hex = k.to_lowercase();
    } else {
        if let Ok(b) = hole(&format!("https://api.adsb.lol/v2/callsign/{}", enc(&k.replace('-', ""))), 8).await {
            jetzt = parse_adsb(&b).into_iter().next();
        }
        if let Some(f) = &jetzt {
            hex = f.hex.to_lowercase();
        } else if let Ok(b) = hole(&format!("https://hexdb.io/reg-hex?reg={}", enc(&k)), 8).await {
            let h = b.trim().to_lowercase();
            if ist_hex(&h) || (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())) {
                hex = h;
            }
        }
    }
    if hex.is_empty() {
        return Err(format!("{k} finde ich gerade nicht in der Luft und auch nicht als Kennzeichen."));
    }
    if jetzt.is_none() {
        if let Ok(b) = hole(&format!("https://api.adsb.lol/v2/hex/{hex}"), 8).await {
            jetzt = parse_adsb(&b).into_iter().next();
        }
    }
    let callsign = jetzt.as_ref().map(|f| f.kennung.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| k.clone());
    // 2) Ganze Bahn von OpenSky (0 = der laufende Flug)
    let t = zeit.and_then(zeit_lesen).unwrap_or(0);
    if let Ok(b) = hole(&format!("https://opensky-network.org/api/tracks/all?icao24={hex}&time={t}"), 12).await {
        let punkte = parse_opensky_track(&b);
        if punkte.len() >= 2 {
            return Ok(Flugbahn { kennung: k, callsign, icao24: hex, punkte, quelle: "OpenSky Network".into(), live: false });
        }
    }
    // 3) Sonst nur der aktuelle Punkt – die Bahn wächst dann live mit
    let Some(f) = jetzt else {
        return Err(format!("Für {k} gibt es gerade keine Flugbahn (nicht in der Luft oder keine Daten)."));
    };
    let nun = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    Ok(Flugbahn {
        kennung: k,
        callsign,
        icao24: hex,
        punkte: vec![[nun.floor(), f.lat, f.lon, (f.hoehe * 0.3048).round()]],
        quelle: "adsb.lol (live)".into(),
        live: true,
    })
}

// ---------- Satelliten ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Satellit {
    pub name: String,
    /// Raumstation (ISS, Tiangong)
    pub station: bool,
    pub l1: String,
    pub l2: String,
}

/// Bahndaten im TLE-Format: je Satellit drei Zeilen (Name, Zeile 1, Zeile 2).
pub fn parse_tle(text: &str) -> Vec<Satellit> {
    let z: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < z.len() {
        if z[i + 1].starts_with("1 ") && z[i + 2].starts_with("2 ") {
            let name = z[i].trim().to_string();
            let station = name.contains("ISS (ZARYA)") || name.contains("TIANHE");
            out.push(Satellit { name, station, l1: z[i + 1].to_string(), l2: z[i + 2].to_string() });
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

pub async fn satelliten() -> Result<Vec<Satellit>, String> {
    let fehler = "Satellitendaten nicht erreichbar (CelesTrak).".to_string();
    let (a, b) = tokio::join!(
        hole("https://celestrak.org/NORAD/elements/gp.php?GROUP=stations&FORMAT=tle", 12),
        hole("https://celestrak.org/NORAD/elements/gp.php?GROUP=visual&FORMAT=tle", 12)
    );
    // Aus „stations“ nur die beiden Raumstationen selbst (der Rest sind angedockte Module und Frachter)
    let mut liste: Vec<Satellit> = a.map(|t| parse_tle(&t)).unwrap_or_default().into_iter().filter(|s| s.station).collect();
    let hell = b.map(|t| parse_tle(&t)).unwrap_or_default();
    liste.extend(hell.into_iter().filter(|s| !s.station).take(60));
    if liste.is_empty() {
        return Err(fehler);
    }
    Ok(liste)
}

// ---------- Raketen ----------

/// Nächste Raketenstarts (The Space Devs, Launch Library 2).
pub fn parse_raketen(body: &str) -> Vec<Value> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    v["results"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| {
                    let pad = &l["pad"];
                    Some(json!({
                        "name": l["name"].as_str()?,
                        "zeit": l["net"].as_str()?,
                        "anbieter": l["launch_service_provider"]["name"].as_str().unwrap_or(""),
                        "ort": pad["location"]["name"].as_str().or_else(|| pad["name"].as_str()).unwrap_or(""),
                        "rampe": pad["name"].as_str().unwrap_or(""),
                        "status": l["status"]["name"].as_str().unwrap_or(""),
                        "status_text": l["status"]["abbrev"].as_str().or_else(|| l["status"]["name"].as_str()).unwrap_or(""),
                        "webcast": l["webcast_live"].as_bool().unwrap_or(false),
                        "lat": zahl(&pad["latitude"])?,
                        "lon": zahl(&pad["longitude"])?,
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub async fn raketen() -> Result<Vec<Value>, String> {
    let body = hole("https://ll.thespacedevs.com/2.3.0/launches/upcoming/?limit=14&mode=normal", 12)
        .await
        .map_err(|e| format!("Startdaten: {e}"))?;
    Ok(parse_raketen(&body))
}

// ---------- Schiffe ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Schiff {
    pub name: String,
    pub mmsi: String,
    pub lat: f64,
    pub lon: f64,
    pub kurs: f64,
    /// Knoten
    pub tempo: f64,
}

/// Eine Meldung von aisstream (`PositionReport`).
pub fn parse_ais(text: &str) -> Option<Schiff> {
    let v: Value = serde_json::from_str(text).ok()?;
    let p = &v["Message"]["PositionReport"];
    let lat = p["Latitude"].as_f64()?;
    let lon = p["Longitude"].as_f64()?;
    // 511 = „Richtung unbekannt“ → Kurs über Grund nehmen
    let kopf = p["TrueHeading"].as_f64().filter(|h| *h < 360.0);
    let m = &v["MetaData"];
    Some(Schiff {
        name: m["ShipName"].as_str().unwrap_or("").trim().to_string(),
        mmsi: m["MMSI"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
        lat,
        lon,
        kurs: kopf.or_else(|| p["Cog"].as_f64()).unwrap_or(0.0),
        tempo: p["Sog"].as_f64().unwrap_or(0.0),
    })
}

/// Schiffe im Umkreis: hört einige Sekunden auf den Live-Strom von aisstream (kostenloser Schlüssel nötig).
pub async fn schiffe(key: &str, lat: f64, lon: f64) -> Result<Vec<Schiff>, String> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let key = key.trim();
    if key.is_empty() {
        return Err("kein aisstream-Schlüssel".into());
    }
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(6), tokio_tungstenite::connect_async("wss://stream.aisstream.io/v0/stream"))
        .await
        .map_err(|_| "aisstream antwortet nicht".to_string())?
        .map_err(|_| "aisstream antwortet nicht".to_string())?;
    let abo = json!({
        "APIKey": key,
        "BoundingBoxes": [[[lat - 1.2, lon - 2.0], [lat + 1.2, lon + 2.0]]],
        "FilterMessageTypes": ["PositionReport"],
    });
    ws.send(Message::Text(abo.to_string())).await.map_err(|_| "aisstream antwortet nicht".to_string())?;
    let mut gefunden: std::collections::BTreeMap<String, Schiff> = Default::default();
    let ende = tokio::time::Instant::now() + Duration::from_secs(5);
    while let Ok(Some(Ok(m))) = tokio::time::timeout_at(ende, ws.next()).await {
        let text = match m {
            Message::Text(t) => t.to_string(),
            Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
            _ => continue,
        };
        if text.contains("\"error\"") {
            let _ = ws.close(None).await;
            return Err("aisstream lehnt den Schlüssel ab.".into());
        }
        if let Some(s) = parse_ais(&text) {
            gefunden.insert(s.mmsi.clone(), s);
            if gefunden.len() >= 200 {
                break;
            }
        }
    }
    let _ = ws.close(None).await;
    Ok(gefunden.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orte_aus_beiden_quellen() {
        let stadt = r#"[{"lat":"46.4981","lon":"11.3548","name":"Bozen","display_name":"Bozen, Südtirol, Italien","addresstype":"city","place_rank":16}]"#;
        let o = parse_nominatim(stadt).unwrap();
        assert_eq!((o.name.as_str(), o.land.as_str(), o.genau), ("Bozen", "Italien", false));
        assert!((o.lat - 46.4981).abs() < 1e-6);
        let land = r#"[{"lat":"42.6","lon":"12.6","name":"Italien","display_name":"Italien","addresstype":"country","place_rank":4}]"#;
        let o = parse_nominatim(land).unwrap();
        assert_eq!(o.name, o.land);
        let strasse = r#"[{"lat":"46.5","lon":"11.35","name":"Laubengasse","display_name":"Laubengasse, Bozen, Italien","addresstype":"road","place_rank":26}]"#;
        assert!(parse_nominatim(strasse).unwrap().genau);
        assert!(parse_nominatim("[]").is_none());
        let om = r#"{"results":[{"name":"Tokio","country":"Japan","latitude":35.69,"longitude":139.69}]}"#;
        assert_eq!(parse_openmeteo_ort(om).unwrap().land, "Japan");
        assert!(parse_openmeteo_ort("{}").is_none());
    }

    #[test]
    fn wetterkarte_nur_mit_echten_werten() {
        assert_eq!(region_fuer("Wetter in Italien").key, "italien");
        assert_eq!(region_fuer("bei uns").key, "suedtirol");
        assert_eq!(region_fuer("irgendwas").key, "deutschland");
        let r = region_fuer("schweiz");
        // Zwei Antworten für zehn Städte: nur diese zwei erscheinen
        let body = r#"[{"current":{"temperature_2m":3.5,"weather_code":71}},{"current":{"temperature_2m":5.0,"weather_code":3}}]"#;
        let k = parse_wetter_karte(r, body);
        assert_eq!(k["staedte"].as_array().unwrap().len(), 2);
        assert_eq!(k["staedte"][0]["name"], "Zürich");
        assert_eq!(k["staedte"][0]["code"], 71);
        assert_eq!(k["bbox"].as_array().unwrap().len(), 4);
        // Kein Internet: leere Liste statt erfundener Temperaturen
        assert!(parse_wetter_karte(r, "kaputt")["staedte"].as_array().unwrap().is_empty());
        // Jede Stadt liegt im Ausschnitt ihrer Region
        for r in REGIONEN {
            for (n, lat, lon) in r.staedte {
                assert!(*lon >= r.bbox[0] && *lon <= r.bbox[2] && *lat >= r.bbox[1] && *lat <= r.bbox[3], "{n} liegt außerhalb von {}", r.key);
            }
        }
    }

    #[test]
    fn weg_aus_osrm() {
        let body = r#"{"routes":[{"distance":278450.2,"duration":10980.0,"geometry":{"coordinates":[[11.35,46.5],[11.4,47.26],[11.58,48.14]]}}]}"#;
        let (km, min, linie) = parse_osrm(body).unwrap();
        assert_eq!((km, min), (278.5, 183));
        assert_eq!(linie.first().unwrap(), &[46.5, 11.35]);
        assert_eq!(linie.last().unwrap(), &[48.14, 11.58]);
        assert!(parse_osrm(r#"{"code":"NoRoute","routes":[]}"#).is_none());
        assert_eq!(modus_von("zu Fuß"), "zu_fuss");
        assert_eq!(modus_von("Fahrrad"), "rad");
        assert_eq!(modus_von(""), "auto");
    }

    #[test]
    fn flugzeuge_und_bahn() {
        let body = r#"{"ac":[
            {"hex":"3c6444","flight":"DLH4AB  ","t":"A320","lat":46.6,"lon":11.2,"alt_baro":36000,"gs":440.5,"track":181.2},
            {"hex":"aaaaaa","r":"I-ABCD","lat":46.5,"lon":11.3,"alt_baro":"ground","gs":0},
            {"hex":"bbbbbb","flight":"OHNEPOS"}]}"#;
        let l = parse_adsb(body);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].kennung.as_str(), l[0].name.as_str(), l[0].hoehe, l[0].kurs), ("DLH4AB", "A320", 36000.0, 181.2));
        assert_eq!((l[1].kennung.as_str(), l[1].hoehe), ("I-ABCD", 0.0));
        let track = r#"{"icao24":"3c6444","path":[[1700000000,46.5,11.3,300,90,false],[1700000060,46.6,11.5,null,90,false]]}"#;
        let p = parse_opensky_track(track);
        assert_eq!(p, vec![[1700000000.0, 46.5, 11.3, 300.0], [1700000060.0, 46.6, 11.5, 0.0]]);
        assert!(parse_opensky_track("[]").is_empty());
        assert!(ist_hex("3c6444") && !ist_hex("DLH4AB") && !ist_hex("ABCDEF"));
        assert_eq!(zeit_lesen("1700000000"), Some(1700000000));
        assert!(zeit_lesen("2026-12-28T14:30").is_some() && zeit_lesen("28.12.2026 14:30").is_some());
        assert!(zeit_lesen("gestern").is_none());
    }

    #[test]
    fn satelliten_raketen_schiffe() {
        let tle = "ISS (ZARYA)             \n1 25544U 98067A   26362.5 .0001 00000+0 1-3 0  9990\n2 25544  51.6 100.0 0005 100.0 260.0 15.5 1\n\
                   KAPUTT\nHST\n1 20580U 90037B   26362.5 .0001 00000+0 1-3 0  9990\n2 20580  28.5 100.0 0002 100.0 260.0 15.2 1\n";
        let s = parse_tle(tle);
        assert_eq!(s.len(), 2);
        assert!(s[0].station && !s[1].station);
        assert_eq!(s[1].name, "HST");
        assert!(s[1].l1.starts_with("1 20580") && s[1].l2.starts_with("2 20580"));
        assert!(parse_tle("").is_empty());

        let r = r#"{"results":[{"name":"Falcon 9 | Starlink","net":"2026-12-29T10:00:00Z","status":{"name":"Go for Launch","abbrev":"Go"},
            "launch_service_provider":{"name":"SpaceX"},"webcast_live":false,
            "pad":{"name":"SLC-40","latitude":28.56,"longitude":"-80.57","location":{"name":"Cape Canaveral, FL, USA"}}},
            {"name":"Ohne Rampe","net":"2026-12-30T10:00:00Z","pad":{}}]}"#;
        let l = parse_raketen(r);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0]["anbieter"].as_str(), l[0]["lon"].as_f64(), l[0]["status_text"].as_str()), (Some("SpaceX"), Some(-80.57), Some("Go")));

        let a = r#"{"MessageType":"PositionReport","MetaData":{"MMSI":247123000,"ShipName":"COSTA  "},
            "Message":{"PositionReport":{"Latitude":44.4,"Longitude":8.9,"Cog":123.4,"Sog":12.1,"TrueHeading":511}}}"#;
        let s = parse_ais(a).unwrap();
        assert_eq!((s.name.as_str(), s.mmsi.as_str(), s.kurs, s.tempo), ("COSTA", "247123000", 123.4, 12.1));
        assert!(parse_ais(r#"{"error":"Api Key Is Not Valid"}"#).is_none());
    }
}
