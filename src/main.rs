use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use serde_json::json;

#[derive(Clone, Debug)]
struct SensorMetrics {
    mac: String,
    label: String,
    brand: String,
    temperature_c: f64,
    humidity: Option<f64>,
    battery: Option<f64>,
    rssi: i8,
    last_seen: u64,
}

#[optimize(speed)]
fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chars = s.chars().filter(|c| !c.is_whitespace());
    while let (Some(h), Some(l)) = (chars.next(), chars.next()) {
        let h_val = h.to_digit(16)? as u8;
        let l_val = l.to_digit(16)? as u8;
        bytes.push((h_val << 4) | l_val);
    }
    Some(bytes)
}

#[optimize(speed)]
fn decode_sensor(
    mac: &str,
    label: &str,
    name: Option<&str>,
    company_id: Option<u16>,
    company_data: Option<&[u8]>,
    service_uuid: Option<u16>,
    service_data: Option<&[u8]>,
    rssi: i8,
    debug: bool,
) -> Option<SensorMetrics> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // 1. Check Govee (Company ID = 60552, or name starting with GVH)
    let is_govee = company_id == Some(60552) || name.map_or(false, |n| n.starts_with("GVH"));
    if is_govee {
        if let Some(data) = company_data {
            if data.len() >= 5 {
                let val_24 = ((data[1] as u32) << 16) | ((data[2] as u32) << 8) | (data[3] as u32);
                let is_negative = (val_24 & 0x800000) != 0;
                let temp_base = val_24 & 0x7FFFFF;
                let temp_c = if is_negative {
                    -(temp_base as f64) / 10000.0
                } else {
                    (temp_base as f64) / 10000.0
                };
                let humidity = (temp_base % 1000) as f64 / 10.0;
                let battery = data[4] as f64;

                if debug {
                    println!("Decoded Govee device [{}]: Temp={:.2}°C, Hum={:.1}%, Batt={:.0}%, RSSI={}",
                        mac, temp_c, humidity, battery, rssi);
                }

                return Some(SensorMetrics {
                    mac: mac.to_string(),
                    label: label.to_string(),
                    brand: "govee".to_string(),
                    temperature_c: temp_c,
                    humidity: Some(humidity),
                    battery: Some(battery),
                    rssi,
                    last_seen: now,
                });
            }
        }
    }

    // 2. Check Xiaomi Mijia custom ATC/PVVX firmware (Service UUID = 0x181a)
    if service_uuid == Some(0x181a) {
        if let Some(data) = service_data {
            if data.len() >= 12 {
                let (temp_c, humidity, battery) = if data.len() < 15 {
                    // ATC format: temperature in 0.1°C, humidity is 1 byte
                    let temp_raw = i16::from_be_bytes([data[6], data[7]]);
                    let temp_c = temp_raw as f64 / 10.0;
                    let humidity = data[8] as f64;
                    let battery = data[9] as f64;
                    (temp_c, humidity, battery)
                } else {
                    // PVVX format: temperature in 0.01°C, humidity is 2 bytes (0.01% units), battery is 1 byte
                    let temp_raw = i16::from_be_bytes([data[6], data[7]]);
                    let temp_c = temp_raw as f64 / 100.0;
                    let hum_raw = u16::from_be_bytes([data[8], data[9]]);
                    let humidity = hum_raw as f64 / 100.0;
                    let battery = data[10] as f64;
                    (temp_c, humidity, battery)
                };

                if debug {
                    println!("Decoded Xiaomi ATC/PVVX device [{}]: Temp={:.2}°C, Hum={:.1}%, Batt={:.0}%, RSSI={}",
                        mac, temp_c, humidity, battery, rssi);
                }

                return Some(SensorMetrics {
                    mac: mac.to_string(),
                    label: label.to_string(),
                    brand: "xiaomi".to_string(),
                    temperature_c: temp_c,
                    humidity: Some(humidity),
                    battery: Some(battery),
                    rssi,
                    last_seen: now,
                });
            }
        }
    }

    // 3. Check Inkbird IBS-TH1 / IBS-TH2 (Name starts with "sps" or "tps")
    let is_inkbird = name.map_or(false, |n| n.starts_with("sps") || n.starts_with("tps"));
    if is_inkbird {
        if let Some(comp_id) = company_id {
            if let Some(data) = company_data {
                if data.len() >= 7 {
                    let temp_c = (comp_id as i16) as f64 / 100.0;
                    let hum_raw = u16::from_le_bytes([data[0], data[1]]);
                    let humidity = hum_raw as f64 / 100.0;
                    let battery = data[5] as f64;

                    if debug {
                        println!("Decoded Inkbird device [{}]: Temp={:.2}°C, Hum={:.1}%, Batt={:.0}%, RSSI={}",
                            mac, temp_c, humidity, battery, rssi);
                    }

                    return Some(SensorMetrics {
                        mac: mac.to_string(),
                        label: label.to_string(),
                        brand: "inkbird".to_string(),
                        temperature_c: temp_c,
                        humidity: Some(humidity),
                        battery: Some(battery),
                        rssi,
                        last_seen: now,
                    });
                }
            }
        }
    }

    // 4. Check RuuviTag RAWv2 (Company ID = 1177 / 0x0499)
    if company_id == Some(1177) {
        if let Some(data) = company_data {
            if data.len() >= 18 && data[0] == 5 {
                let temp_raw = i16::from_be_bytes([data[1], data[2]]);
                if temp_raw != i16::MIN {
                    let temp_c = temp_raw as f64 * 0.005;
                    let hum_raw = u16::from_be_bytes([data[3], data[4]]);
                    let humidity = if hum_raw != u16::MAX {
                        Some(hum_raw as f64 * 0.0025)
                    } else {
                        None
                    };

                    let power_info = u16::from_be_bytes([data[13], data[14]]);
                    let voltage_mv = (power_info >> 5) + 1600;
                    let voltage_v = voltage_mv as f64 / 1000.0;
                    // Linear estimation: 3.0V -> 100%, 2.5V -> 0%
                    let battery = (((voltage_v - 2.5) / 0.5) * 100.0).clamp(0.0, 100.0);

                    if debug {
                        println!("Decoded RuuviTag device [{}]: Temp={:.2}°C, Hum={:?}%, Batt={:.0}% ({:.3}V), RSSI={}",
                            mac, temp_c, humidity, battery, voltage_v, rssi);
                    }

                    return Some(SensorMetrics {
                        mac: mac.to_string(),
                        label: label.to_string(),
                        brand: "ruuvitag".to_string(),
                        temperature_c: temp_c,
                        humidity,
                        battery: Some(battery),
                        rssi,
                        last_seen: now,
                    });
                }
            }
        }
    }

    None
}

#[optimize(size)]
fn print_help() {
    println!("BLE Sensor Exporter {}", env!("CARGO_PKG_VERSION"));
    println!("Usage: ble-sensor-exporter [options]");
    println!();
    println!("Options:");
    println!("  -prom-port <port>       Port for Prometheus metrics (default: 9103)");
    println!("  -enable-prom <true|false> Enable/disable Prometheus endpoint (default: true)");
    println!("  -otlp-endpoint <url>    OTLP HTTP receiver endpoint (e.g. http://localhost:4318/v1/metrics)");
    println!("  -interval <secs>        OTLP metric push interval in seconds (default: 15)");
    println!("  -mac <address>          Target MAC address to monitor (can specify multiple times)");
    println!("  -location <mac=location_name> Custom location label for a MAC address (can specify multiple times, e.g. AA:BB:CC:DD:EE:FF=living_room)");
    println!("  -debug                  Enable verbose debug logging");
    println!("  -h, --help              Print this help menu");
}

fn start_bt_monitor(
    target_macs: Vec<String>,
    labels: HashMap<String, String>,
    metrics_map: Arc<RwLock<HashMap<String, SensorMetrics>>>,
    debug: bool,
) {
    thread::spawn(move || {
        loop {
            if debug {
                println!("Spawning Bluetooth monitoring processes...");
            }
            
            // Spawn hcitool lescan
            let mut lescan_child = match Command::new("hcitool")
                .args(&["lescan", "--duplicates", "--passive"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Failed to spawn hcitool lescan: {}. Retrying in 5s...", e);
                    thread::sleep(Duration::from_secs(5));
                    continue;
                }
            };

            // Spawn btmon
            let mut btmon_child = match Command::new("btmon")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Failed to spawn btmon: {}. Retrying in 5s...", e);
                    let _ = lescan_child.kill();
                    let _ = lescan_child.wait();
                    thread::sleep(Duration::from_secs(5));
                    continue;
                }
            };

            let stdout = btmon_child.stdout.take().unwrap();
            let reader = BufReader::new(stdout);

            let mut current_address: Option<String> = None;
            let mut current_name: Option<String> = None;
            let mut current_rssi: Option<i8> = None;
            let mut current_company_id: Option<u16> = None;
            let mut current_company_data: Option<Vec<u8>> = None;
            let mut current_service_uuid: Option<u16> = None;
            let mut current_service_data: Option<Vec<u8>> = None;

            let mut expecting_company_data = false;
            let mut expecting_service_data = false;

            for line_result in reader.lines() {
                let line = match line_result {
                    Ok(l) => l,
                    Err(_) => break,
                };

                let line_trimmed = line.trim();
                
                if line_trimmed.starts_with("Address:") {
                    // Start of a new advertisement report
                    current_address = None;
                    current_name = None;
                    current_rssi = None;
                    current_company_id = None;
                    current_company_data = None;
                    current_service_uuid = None;
                    current_service_data = None;
                    expecting_company_data = false;
                    expecting_service_data = false;

                    let parts: Vec<&str> = line_trimmed.split_whitespace().collect();
                    if parts.len() >= 2 {
                        current_address = Some(parts[1].to_uppercase());
                    }
                } else if line_trimmed.starts_with("Name (complete):") || line_trimmed.starts_with("Name (short):") {
                    let parts: Vec<&str> = line_trimmed.split(':').collect();
                    if parts.len() >= 2 {
                        current_name = Some(parts[1].trim().to_string());
                    }
                } else if line_trimmed.starts_with("Company:") {
                    expecting_company_data = true;
                    expecting_service_data = false;
                    if let Some(open_idx) = line_trimmed.rfind('(') {
                        if let Some(close_idx) = line_trimmed.rfind(')') {
                            if open_idx < close_idx {
                                let id_str = &line_trimmed[open_idx + 1..close_idx];
                                if let Ok(id) = id_str.parse::<u16>() {
                                    current_company_id = Some(id);
                                }
                            }
                        }
                    }
                } else if line_trimmed.starts_with("Service Data:") || line_trimmed.starts_with("Service Data (16-bit UUID):") {
                    expecting_service_data = true;
                    expecting_company_data = false;
                    if let Some(open_idx) = line_trimmed.rfind('(') {
                        if let Some(close_idx) = line_trimmed.rfind(')') {
                            if open_idx < close_idx {
                                let uuid_str = &line_trimmed[open_idx + 1..close_idx];
                                let clean_uuid_str = uuid_str.trim_start_matches("0x").trim_start_matches("0X");
                                if let Ok(uuid) = u16::from_str_radix(clean_uuid_str, 16) {
                                    current_service_uuid = Some(uuid);
                                }
                            }
                        }
                    }
                } else if line_trimmed.starts_with("Data:") {
                    let hex_str = line_trimmed.trim_start_matches("Data:").trim().replace(" ", "");
                    if let Some(bytes) = decode_hex(&hex_str) {
                        if expecting_company_data {
                            current_company_data = Some(bytes);
                        } else if expecting_service_data {
                            current_service_data = Some(bytes);
                        }
                    }
                    expecting_company_data = false;
                    expecting_service_data = false;
                } else if line_trimmed.starts_with("RSSI:") {
                    let parts: Vec<&str> = line_trimmed.split_whitespace().collect();
                    if parts.len() >= 2 {
                        if let Ok(r) = parts[1].parse::<i8>() {
                            current_rssi = Some(r);
                        }
                    }

                    // End of report, trigger decoding
                    if let Some(addr) = current_address.clone() {
                        if target_macs.is_empty() || target_macs.contains(&addr) {
                            let label = labels.get(&addr).cloned().unwrap_or_else(|| addr.clone());
                            let rssi_val = current_rssi.unwrap_or(0);
                            
                            if let Some(metrics) = decode_sensor(
                                &addr,
                                &label,
                                current_name.as_deref(),
                                current_company_id,
                                current_company_data.as_deref(),
                                current_service_uuid,
                                current_service_data.as_deref(),
                                rssi_val,
                                debug,
                            ) {
                                if let Ok(mut map) = metrics_map.write() {
                                    map.insert(addr, metrics);
                                }
                            }
                        }
                    }
                }
            }

            // Clean up processes
            let _ = lescan_child.kill();
            let _ = btmon_child.kill();
            let _ = lescan_child.wait();
            let _ = btmon_child.wait();

            eprintln!("Bluetooth monitoring processes exited. Restarting in 5s...");
            thread::sleep(Duration::from_secs(5));
        }
    });
}

#[optimize(speed)]
fn generate_prometheus_metrics(metrics_map: Arc<RwLock<HashMap<String, SensorMetrics>>>) -> String {
    let mut out = String::new();
    let map = match metrics_map.read() {
        Ok(m) => m,
        Err(_) => return out,
    };

    if map.is_empty() {
        return out;
    }

    // Temperature C
    out.push_str("# HELP sensor_temperature_celsius Temperature in Celsius\n");
    out.push_str("# TYPE sensor_temperature_celsius gauge\n");
    for val in map.values() {
        out.push_str(&format!(
            "sensor_temperature_celsius{{location=\"{}\",mac=\"{}\",brand=\"{}\"}} {}\n",
            val.label, val.mac, val.brand, val.temperature_c
        ));
    }

    // Temperature F
    out.push_str("# HELP sensor_temperature_fahrenheit Temperature in Fahrenheit\n");
    out.push_str("# TYPE sensor_temperature_fahrenheit gauge\n");
    for val in map.values() {
        let temp_f = val.temperature_c * 1.8 + 32.0;
        out.push_str(&format!(
            "sensor_temperature_fahrenheit{{location=\"{}\",mac=\"{}\",brand=\"{}\"}} {}\n",
            val.label, val.mac, val.brand, temp_f
        ));
    }

    // Humidity
    out.push_str("# HELP sensor_humidity_percent Relative humidity percentage\n");
    out.push_str("# TYPE sensor_humidity_percent gauge\n");
    for val in map.values() {
        if let Some(humidity) = val.humidity {
            out.push_str(&format!(
                "sensor_humidity_percent{{location=\"{}\",mac=\"{}\",brand=\"{}\"}} {}\n",
                val.label, val.mac, val.brand, humidity
            ));
        }
    }

    // Battery
    out.push_str("# HELP sensor_battery_percent Battery level percentage\n");
    out.push_str("# TYPE sensor_battery_percent gauge\n");
    for val in map.values() {
        if let Some(battery) = val.battery {
            out.push_str(&format!(
                "sensor_battery_percent{{location=\"{}\",mac=\"{}\",brand=\"{}\"}} {}\n",
                val.label, val.mac, val.brand, battery
            ));
        }
    }

    // RSSI
    out.push_str("# HELP sensor_rssi_dbm Bluetooth signal strength (RSSI)\n");
    out.push_str("# TYPE sensor_rssi_dbm gauge\n");
    for val in map.values() {
        out.push_str(&format!(
            "sensor_rssi_dbm{{location=\"{}\",mac=\"{}\",brand=\"{}\"}} {}\n",
            val.label, val.mac, val.brand, val.rssi
        ));
    }

    // Last seen epoch seconds
    out.push_str("# HELP sensor_last_seen_seconds Timestamp of last packet in epoch seconds\n");
    out.push_str("# TYPE sensor_last_seen_seconds gauge\n");
    for val in map.values() {
        out.push_str(&format!(
            "sensor_last_seen_seconds{{location=\"{}\",mac=\"{}\",brand=\"{}\"}} {}\n",
            val.label, val.mac, val.brand, val.last_seen
        ));
    }

    out
}

#[optimize(size)]
fn get_hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "localhost".to_string())
}

fn push_otlp_metrics(
    otlp_endpoint: &str,
    metrics_map: Arc<RwLock<HashMap<String, SensorMetrics>>>,
    debug: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let map = match metrics_map.read() {
        Ok(m) => m,
        Err(_) => return Ok(()),
    };

    if map.is_empty() {
        return Ok(());
    }

    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_nanos()
        .to_string();

    let mut otlp_metrics = Vec::new();

    for val in map.values() {
        let dp_attribs = json!([
            {"key": "location", "value": {"stringValue": val.label.clone()}},
            {"key": "mac", "value": {"stringValue": val.mac.clone()}},
            {"key": "brand", "value": {"stringValue": val.brand.clone()}}
        ]);

        let temp_f = val.temperature_c * 1.8 + 32.0;

        // Temperature C
        otlp_metrics.push(json!({
            "name": "sensor.temperature.celsius",
            "description": "Temperature in Celsius",
            "unit": "Cel",
            "gauge": {
                "dataPoints": [{
                    "timeUnixNano": now_nanos,
                    "asDouble": val.temperature_c,
                    "attributes": dp_attribs
                }]
            }
        }));

        // Temperature F
        otlp_metrics.push(json!({
            "name": "sensor.temperature.fahrenheit",
            "description": "Temperature in Fahrenheit",
            "unit": "F",
            "gauge": {
                "dataPoints": [{
                    "timeUnixNano": now_nanos,
                    "asDouble": temp_f,
                    "attributes": dp_attribs
                }]
            }
        }));

        // Humidity
        if let Some(humidity) = val.humidity {
            otlp_metrics.push(json!({
                "name": "sensor.humidity",
                "description": "Relative humidity percentage",
                "unit": "%",
                "gauge": {
                    "dataPoints": [{
                        "timeUnixNano": now_nanos,
                        "asDouble": humidity,
                        "attributes": dp_attribs
                    }]
                }
            }));
        }

        // Battery
        if let Some(battery) = val.battery {
            otlp_metrics.push(json!({
                "name": "sensor.battery",
                "description": "Battery level percentage",
                "unit": "%",
                "gauge": {
                    "dataPoints": [{
                        "timeUnixNano": now_nanos,
                        "asDouble": battery,
                        "attributes": dp_attribs
                    }]
                }
            }));
        }

        // RSSI
        otlp_metrics.push(json!({
            "name": "sensor.rssi",
            "description": "Bluetooth signal strength (RSSI)",
            "unit": "dBm",
            "gauge": {
                "dataPoints": [{
                    "timeUnixNano": now_nanos,
                    "asDouble": val.rssi as f64,
                    "attributes": dp_attribs
                }]
            }
        }));
    }

    let payload = json!({
        "resourceMetrics": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": "ble-sensor-exporter"}},
                    {"key": "host.name", "value": {"stringValue": get_hostname()}}
                ]
            },
            "scopeMetrics": [{
                "scope": {"name": "ble.sensor.metrics"},
                "metrics": otlp_metrics
            }]
        }]
    });

    if debug {
        println!("Sending OTLP payload to {}", otlp_endpoint);
    }

    match ureq::post(otlp_endpoint)
        .header("Content-Type", "application/json")
        .send_json(&payload)
    {
        Ok(mut response) => {
            if debug {
                println!(
                    "OTLP push successful. Status: {}, Response: {}",
                    response.status(),
                    response.body_mut().read_to_string().unwrap_or_default()
                );
            }
            Ok(())
        }
        Err(e) => Err(format!("OTLP push request failed: {}", e).into()),
    }
}

#[optimize(size)]
fn start_otlp_push_loop(
    otlp_endpoint: String,
    metrics_map: Arc<RwLock<HashMap<String, SensorMetrics>>>,
    interval_secs: u64,
    debug: bool,
) {
    if otlp_endpoint.is_empty() {
        if debug {
            println!("OTLP endpoint is empty. OTLP push is disabled.");
        }
        return;
    }

    if debug {
        println!(
            "Starting background OTLP push loop targeting {} every {} seconds",
            otlp_endpoint, interval_secs
        );
    }

    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(interval_secs));
        if let Err(e) = push_otlp_metrics(&otlp_endpoint, metrics_map.clone(), debug) {
            eprintln!("Error pushing OTLP metrics: {}", e);
        }
    });
}

fn run_prometheus_server_blocking(
    port: u16,
    metrics_map: Arc<RwLock<HashMap<String, SensorMetrics>>>,
    debug: bool,
) {
    let listener = match TcpListener::bind(format!("0.0.0.0:{}", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to bind to Prometheus port {}: {}", port, e);
            std::process::exit(1);
        }
    };

    println!("Prometheus metrics server running on port {}", port);

    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(s) => s,
            Err(_) => continue,
        };
        let metrics_map = metrics_map.clone();
        
        thread::spawn(move || {
            let mut buffer = [0; 1024];
            let _ = stream.read(&mut buffer);
            let req_str = String::from_utf8_lossy(&buffer);
            
            if req_str.starts_with("GET /metrics") {
                if debug {
                    println!("Prometheus server: GET /metrics");
                }
                let metrics_data = generate_prometheus_metrics(metrics_map);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    metrics_data.len(),
                    metrics_data
                );
                let _ = stream.write_all(response.as_bytes());
            } else {
                let response = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found";
                let _ = stream.write_all(response.as_bytes());
            }
            let _ = stream.flush();
        });
    }
}

#[optimize(size)]
fn main() {
    let mut prom_port = 9103;
    let mut enable_prom = true;
    let mut otlp_endpoint = String::new();
    let mut interval = 15;
    let mut target_macs = Vec::new();
    let mut labels = HashMap::new();
    let mut debug = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-prom-port" => {
                if let Some(val) = args.next() {
                    prom_port = val.parse().unwrap_or(9103);
                }
            }
            "-enable-prom" => {
                if let Some(val) = args.next() {
                    enable_prom = val.parse().unwrap_or(true);
                }
            }
            "-otlp-endpoint" => {
                if let Some(val) = args.next() {
                    otlp_endpoint = val;
                }
            }
            "-interval" => {
                if let Some(val) = args.next() {
                    interval = val.parse().unwrap_or(15);
                }
            }
            "-mac" => {
                if let Some(val) = args.next() {
                    target_macs.push(val.to_uppercase());
                }
            }
            "-labels" | "-location" | "-locations" => {
                if let Some(val) = args.next() {
                    if let Some((mac, label)) = val.split_once('=') {
                        labels.insert(mac.to_uppercase(), label.to_string());
                    }
                }
            }
            "-debug" => {
                debug = true;
            }
            "-h" | "--help" | "-help" => {
                print_help();
                std::process::exit(0);
            }
            _ => {
                eprintln!("Unknown argument: {}", arg);
                print_help();
                std::process::exit(1);
            }
        }
    }

    if debug {
        println!("Configuration loaded:");
        println!("  prom_port: {}", prom_port);
        println!("  enable_prom: {}", enable_prom);
        println!("  otlp_endpoint: {}", otlp_endpoint);
        println!("  interval: {}", interval);
        println!("  target_macs: {:?}", target_macs);
        println!("  labels: {:?}", labels);
        println!("  debug: {}", debug);
    }

    let metrics_map = Arc::new(RwLock::new(HashMap::new()));

    // Start Bluetooth monitoring
    start_bt_monitor(target_macs, labels, metrics_map.clone(), debug);

    // Start OTLP push loop
    start_otlp_push_loop(otlp_endpoint, metrics_map.clone(), interval, debug);

    // Start Prometheus endpoint
    if enable_prom {
        run_prometheus_server_blocking(prom_port, metrics_map, debug);
    } else {
        println!("Prometheus server is disabled. Running background threads only.");
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_hex_valid() {
        let decoded = decode_hex("00 03 BF 30 4E 00").unwrap();
        assert_eq!(decoded, vec![0x00, 0x03, 0xBF, 0x30, 0x4E, 0x00]);
    }

    #[test]
    fn test_govee_decoding() {
        let data = vec![0x00, 0x03, 0xBF, 0x30, 0x4E, 0x00];
        let decoded = decode_sensor(
            "AA:BB:CC:DD:EE:FF",
            "location1",
            None,
            Some(60552),
            Some(&data),
            None,
            None,
            -30,
            false,
        ).unwrap();
        assert_eq!(decoded.brand, "govee");
        assert!((decoded.temperature_c - 24.5552).abs() < 1e-4);
        assert!((decoded.humidity.unwrap() - 55.2).abs() < 1e-4);
        assert_eq!(decoded.battery.unwrap(), 78.0);
    }

    #[test]
    fn test_xiaomi_atc_decoding() {
        let mut data = vec![0; 12];
        data[6] = 0x00;
        data[7] = 0xE1; // 225 = 22.5°C
        data[8] = 53;   // 53%
        data[9] = 78;   // 78%
        let decoded = decode_sensor(
            "AA:BB:CC:DD:EE:FF",
            "location1",
            None,
            None,
            None,
            Some(0x181a),
            Some(&data),
            -30,
            false,
        ).unwrap();
        assert_eq!(decoded.brand, "xiaomi");
        assert!((decoded.temperature_c - 22.5).abs() < 1e-4);
        assert_eq!(decoded.humidity.unwrap(), 53.0);
        assert_eq!(decoded.battery.unwrap(), 78.0);
    }

    #[test]
    fn test_xiaomi_pvvx_decoding() {
        let mut data = vec![0; 15];
        data[6] = 0x08;
        data[7] = 0xCA; // 2250 = 22.5°C
        data[8] = 0x14;
        data[9] = 0xB4; // 5300 = 53%
        data[10] = 78;
        let decoded = decode_sensor(
            "AA:BB:CC:DD:EE:FF",
            "location1",
            None,
            None,
            None,
            Some(0x181a),
            Some(&data),
            -30,
            false,
        ).unwrap();
        assert_eq!(decoded.brand, "xiaomi");
        assert!((decoded.temperature_c - 22.5).abs() < 1e-4);
        assert!((decoded.humidity.unwrap() - 53.0).abs() < 1e-4);
        assert_eq!(decoded.battery.unwrap(), 78.0);
    }

    #[test]
    fn test_inkbird_decoding() {
        let data = vec![0x50, 0x14, 0x00, 0x00, 0x08, 0x64, 0x00];
        let decoded = decode_sensor(
            "AA:BB:CC:DD:EE:FF",
            "location1",
            Some("sps_temp"),
            Some(2204),
            Some(&data),
            None,
            None,
            -30,
            false,
        ).unwrap();
        assert_eq!(decoded.brand, "inkbird");
        assert!((decoded.temperature_c - 22.04).abs() < 1e-4);
        assert!((decoded.humidity.unwrap() - 52.0).abs() < 1e-4);
        assert_eq!(decoded.battery.unwrap(), 100.0);
    }

    #[test]
    fn test_ruuvitag_decoding() {
        let mut data = vec![0; 18];
        data[0] = 5;
        data[1] = 0x09;
        data[2] = 0x20; // 11.68 °C
        data[3] = 0x4E;
        data[4] = 0x20; // 50%
        data[13] = 0xAC;
        data[14] = 0xFC; // ~2.98 V
        let decoded = decode_sensor(
            "AA:BB:CC:DD:EE:FF",
            "location1",
            None,
            Some(1177),
            Some(&data),
            None,
            None,
            -30,
            false,
        ).unwrap();
        assert_eq!(decoded.brand, "ruuvitag");
        assert!((decoded.temperature_c - 11.68).abs() < 1e-4);
        assert!((decoded.humidity.unwrap() - 50.0).abs() < 1e-4);
        assert!((decoded.battery.unwrap() - 96.6).abs() < 1e-1);
    }
}
