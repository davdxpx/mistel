//! adb with made-up answers, for the tests.

use std::sync::Mutex;
use std::time::Duration;

use super::adb::{Adb, Out};

/// The first rule whose words all appear in a call answers it; a call no rule answers is an error.
pub struct Fake {
    pub rules: Vec<(Vec<String>, Out)>,
    pub calls: Mutex<Vec<(String, Option<Vec<u8>>)>>,
}

impl Fake {
    pub fn new(rules: Vec<(Vec<&str>, &str)>) -> Fake {
        Fake {
            rules: rules
                .into_iter()
                .map(|(w, t)| {
                    (
                        w.into_iter().map(String::from).collect(),
                        Out {
                            ok: true,
                            stdout: t.as_bytes().to_vec(),
                            stderr: String::new(),
                        },
                    )
                })
                .collect(),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// A rule whose call fails, with adb's words on standard error.
    pub fn failing(mut self, words: Vec<&str>, stderr: &str) -> Fake {
        let o = Out {
            ok: false,
            stdout: Vec::new(),
            stderr: stderr.into(),
        };
        self.rules
            .insert(0, (words.into_iter().map(String::from).collect(), o));
        self
    }

    pub fn lines(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.0.clone())
            .collect()
    }

    pub fn input(&self, i: usize) -> String {
        String::from_utf8(self.calls.lock().unwrap()[i].1.clone().unwrap_or_default()).unwrap()
    }
}

impl Adb for Fake {
    fn run(&self, args: &[&str], input: Option<&[u8]>, _: Duration) -> Result<Out, String> {
        let line = args.join(" ");
        // an answer may name the id of the last command sent ({id}), as Peanuts' status file does
        let id = self
            .calls
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|(l, _)| {
                l.split_once("-e id '")
                    .and_then(|(_, r)| r.split_once('\''))
                    .map(|(id, _)| id.to_string())
            })
            .unwrap_or_default();
        self.calls
            .lock()
            .unwrap()
            .push((line.clone(), input.map(<[u8]>::to_vec)));
        self.rules
            .iter()
            .find(|(w, _)| w.iter().all(|x| line.contains(x.as_str())))
            .map(|(_, o)| Out {
                stdout: String::from_utf8_lossy(&o.stdout)
                    .replace("{id}", &id)
                    .into_bytes(),
                ..o.clone()
            })
            .ok_or_else(|| format!("no made-up answer for: {line}"))
    }
}
