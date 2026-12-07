//! Optional CSV output: experiments always write rows, and they go nowhere unless
//! `--csv <file>` was given.

use std::{
    fmt::Display,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

use crate::bench::Stats;

/// A CSV sink that is either a buffered file or disabled.
pub struct Csv(Option<BufWriter<File>>);

impl Csv {
    /// Creates `path`, or returns a disabled sink when `path` is `None`.
    pub fn create(path: Option<&Path>) -> Result<Csv, String> {
        let file = path
            .map(|p| File::create(p).map_err(|e| format!("creating {}: {e}", p.display())))
            .transpose()?;
        Ok(Csv(file.map(BufWriter::new)))
    }

    /// Writes one comma-separated row. Fields must not contain commas or newlines.
    pub fn row<T: Display>(&mut self, fields: impl IntoIterator<Item = T>) -> Result<(), String> {
        let Some(w) = self.0.as_mut() else {
            return Ok(());
        };
        let line = fields
            .into_iter()
            .map(|f| f.to_string())
            .collect::<Vec<_>>()
            .join(",");
        writeln!(w, "{line}").map_err(|e| format!("writing csv: {e}"))
    }

    /// Header row: `keys`, then `ns`, then one column per counter.
    pub fn header(&mut self, keys: &[&str], counters: &[String]) -> Result<(), String> {
        let cols = keys.iter().map(|k| k.to_string()).chain(["ns".to_string()]);
        self.row(cols.chain(counters.iter().cloned()))
    }

    /// Data row: `keys`, then median ns and every counter median divided by `units`
    /// (elements, accesses, steps...), at full precision.
    pub fn measurement(&mut self, keys: &[String], s: &Stats, units: f64) -> Result<(), String> {
        let ns = s.median.as_secs_f64() * 1e9 / units;
        let per_unit = s.counters.iter().map(|&v| (v as f64 / units).to_string());
        self.row(keys.iter().cloned().chain([ns.to_string()]).chain(per_unit))
    }

    /// Flushes buffered rows, reporting any write error that a plain drop would hide.
    pub fn finish(self) -> Result<(), String> {
        match self.0 {
            Some(mut w) => w.flush().map_err(|e| format!("flushing csv: {e}")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_sink_accepts_rows() {
        let mut csv = Csv::create(None).unwrap();
        csv.row(["a", "b"]).unwrap();
        csv.finish().unwrap();
    }

    #[test]
    fn writes_rows_to_file() {
        let path = std::env::temp_dir().join(format!("cachebench-csv-{}.csv", std::process::id()));
        let mut csv = Csv::create(Some(&path)).unwrap();
        csv.row(["k", "ns"]).unwrap();
        csv.row([1.to_string(), 0.5.to_string()]).unwrap();
        csv.finish().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(text, "k,ns\n1,0.5\n");
    }
}
