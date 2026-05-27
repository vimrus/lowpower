use std::io::Read;
use std::net::IpAddr;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use duckdb_rs::Connection;
use duckdb_rs::core::{DataChunkHandle, Inserter, LogicalTypeId};
use duckdb_rs::types::DuckString;
use duckdb_rs::vscalar::{ScalarFunctionSignature, VScalar};
use maxminddb::Reader;
use maxminddb::geoip2::City;

pub type GeoIpReader = Arc<Reader<Vec<u8>>>;

/// Embedded GeoLite2-City database compressed with zstd.
const EMBEDDED_MMDB_ZST: &[u8] = include_bytes!("../data/GeoLite2-City.mmdb.zst");

/// Lazily decompressed embedded reader.
static EMBEDDED_READER: OnceLock<GeoIpReader> = OnceLock::new();

/// Load an mmdb file from disk.
pub fn load_mmdb(path: &std::path::Path) -> Result<GeoIpReader, Box<dyn std::error::Error>> {
    let reader = Reader::open_readfile(path)?;
    Ok(Arc::new(reader))
}

/// Get the embedded reader, decompressing it on first call (one-time cost).
pub fn embedded_reader() -> GeoIpReader {
    EMBEDDED_READER
        .get_or_init(|| {
            let mut decompressed = Vec::with_capacity(70_000_000);
            zstd::Decoder::new(EMBEDDED_MMDB_ZST)
                .expect("valid zstd data")
                .read_to_end(&mut decompressed)
                .expect("decompression succeeds");
            Arc::new(Reader::from_source(decompressed).expect("valid mmdb data"))
        })
        .clone()
}

/// Register all 6 geoip UDFs on a DuckDB connection.
pub fn register_udfs(
    conn: &Connection,
    reader: &GeoIpReader,
) -> Result<(), Box<dyn std::error::Error>> {
    conn.register_scalar_function_with_state::<GeoIpCountry>("geoip_country", reader)?;
    conn.register_scalar_function_with_state::<GeoIpCountryCode>("geoip_country_code", reader)?;
    conn.register_scalar_function_with_state::<GeoIpRegion>("geoip_region", reader)?;
    conn.register_scalar_function_with_state::<GeoIpCity>("geoip_city", reader)?;
    conn.register_scalar_function_with_state::<GeoIpLatitude>("geoip_latitude", reader)?;
    conn.register_scalar_function_with_state::<GeoIpLongitude>("geoip_longitude", reader)?;
    Ok(())
}

// ── Field extractors ─────────────────────────────────────────────

fn extract_country(city: &City) -> Option<String> {
    city.country
        .as_ref()
        .and_then(|c| c.names.as_ref())
        .and_then(|n| n.get("en"))
        .map(|s| s.to_string())
}

fn extract_country_code(city: &City) -> Option<String> {
    city.country
        .as_ref()
        .and_then(|c| c.iso_code.as_ref())
        .map(|s| s.to_string())
}

fn extract_region(city: &City) -> Option<String> {
    city.subdivisions
        .as_ref()
        .and_then(|s| s.first())
        .and_then(|s| s.names.as_ref())
        .and_then(|n| n.get("en"))
        .map(|s| s.to_string())
}

fn extract_city(city: &City) -> Option<String> {
    city.city
        .as_ref()
        .and_then(|c| c.names.as_ref())
        .and_then(|n| n.get("en"))
        .map(|s| s.to_string())
}

fn extract_latitude(city: &City) -> Option<f64> {
    city.location.as_ref().and_then(|l| l.latitude)
}

fn extract_longitude(city: &City) -> Option<f64> {
    city.location.as_ref().and_then(|l| l.longitude)
}

// ── Shared invoke helpers ────────────────────────────────────────

unsafe fn invoke_string_udf(
    state: &GeoIpReader,
    input: &mut DataChunkHandle,
    output: &mut dyn duckdb_rs::vtab::arrow::WritableVector,
    extract: fn(&City) -> Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let input_vec = input.flat_vector(0);
    let raw = input_vec.as_slice_with_len::<duckdb_rs::ffi::duckdb_string_t>(input.len());
    let mut output_vec = output.flat_vector();

    for i in 0..input.len() {
        if input_vec.row_is_null(i as u64) {
            output_vec.set_null(i);
            continue;
        }
        let mut tmp = raw[i];
        let ip_str = DuckString::new(&mut tmp).as_str();
        let ip = match IpAddr::from_str(&ip_str) {
            Ok(ip) => ip,
            Err(_) => {
                output_vec.set_null(i);
                continue;
            }
        };
        let city = match state.lookup::<City>(ip) {
            Ok(c) => c,
            Err(_) => {
                output_vec.set_null(i);
                continue;
            }
        };
        match extract(&city) {
            Some(val) => output_vec.insert(i, val.as_str()),
            None => output_vec.set_null(i),
        }
    }
    Ok(())
}

unsafe fn invoke_double_udf(
    state: &GeoIpReader,
    input: &mut DataChunkHandle,
    output: &mut dyn duckdb_rs::vtab::arrow::WritableVector,
    extract: fn(&City) -> Option<f64>,
) -> Result<(), Box<dyn std::error::Error>> {
    let input_vec = input.flat_vector(0);
    let raw = input_vec.as_slice_with_len::<duckdb_rs::ffi::duckdb_string_t>(input.len());
    let mut output_vec = output.flat_vector();
    let data_ptr = output_vec.as_mut_ptr::<f64>();

    for i in 0..input.len() {
        if input_vec.row_is_null(i as u64) {
            output_vec.set_null(i);
            continue;
        }
        let mut tmp = raw[i];
        let ip_str = DuckString::new(&mut tmp).as_str();
        let ip = match IpAddr::from_str(&ip_str) {
            Ok(ip) => ip,
            Err(_) => {
                output_vec.set_null(i);
                continue;
            }
        };
        let city = match state.lookup::<City>(ip) {
            Ok(c) => c,
            Err(_) => {
                output_vec.set_null(i);
                continue;
            }
        };
        match extract(&city) {
            Some(val) => unsafe { *data_ptr.add(i) = val },
            None => output_vec.set_null(i),
        }
    }
    Ok(())
}

// ── UDF definitions ──────────────────────────────────────────────

macro_rules! string_geoip_udf {
    ($name:ident, $func:literal, $extract:ident) => {
        pub struct $name;
        impl VScalar for $name {
            type State = GeoIpReader;
            unsafe fn invoke(
                state: &Self::State,
                input: &mut DataChunkHandle,
                output: &mut dyn duckdb_rs::vtab::arrow::WritableVector,
            ) -> Result<(), Box<dyn std::error::Error>> {
                unsafe { invoke_string_udf(state, input, output, $extract) }
            }
            fn signatures() -> Vec<ScalarFunctionSignature> {
                vec![ScalarFunctionSignature::exact(
                    vec![LogicalTypeId::Varchar.into()],
                    LogicalTypeId::Varchar.into(),
                )]
            }
        }
    };
}

macro_rules! double_geoip_udf {
    ($name:ident, $func:literal, $extract:ident) => {
        pub struct $name;
        impl VScalar for $name {
            type State = GeoIpReader;
            unsafe fn invoke(
                state: &Self::State,
                input: &mut DataChunkHandle,
                output: &mut dyn duckdb_rs::vtab::arrow::WritableVector,
            ) -> Result<(), Box<dyn std::error::Error>> {
                unsafe { invoke_double_udf(state, input, output, $extract) }
            }
            fn signatures() -> Vec<ScalarFunctionSignature> {
                vec![ScalarFunctionSignature::exact(
                    vec![LogicalTypeId::Varchar.into()],
                    LogicalTypeId::Double.into(),
                )]
            }
        }
    };
}

string_geoip_udf!(GeoIpCountry, "geoip_country", extract_country);
string_geoip_udf!(GeoIpCountryCode, "geoip_country_code", extract_country_code);
string_geoip_udf!(GeoIpRegion, "geoip_region", extract_region);
string_geoip_udf!(GeoIpCity, "geoip_city", extract_city);
double_geoip_udf!(GeoIpLatitude, "geoip_latitude", extract_latitude);
double_geoip_udf!(GeoIpLongitude, "geoip_longitude", extract_longitude);
