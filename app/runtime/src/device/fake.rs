//! adb with made-up answers, for the tests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use super::adb::{Adb, Out};

/// The first rule whose words all appear in a call answers it; a call no rule answers is an error.
pub struct Fake {
    pub rules: Vec<(Vec<String>, Out)>,
    /// Rules that answer in turn, the last answer again once they run out; asked before `rules`.
    pub seqs: Vec<(Vec<String>, Vec<Out>, AtomicUsize)>,
    pub calls: Mutex<Vec<(String, Option<Vec<u8>>)>>,
}

impl Fake {
    pub fn new(rules: Vec<(Vec<&str>, &str)>) -> Fake {
        Fake {
            // no game runs on the device, unless a rule says one does
            rules: rules
                .into_iter()
                .chain([(vec!["pidof"], "")])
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
            seqs: Vec::new(),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// A rule that answers in turn: the first call gets the first answer, and so on; the last one stays.
    pub fn seq(self, words: Vec<&str>, answers: Vec<String>) -> Fake {
        let outs = answers
            .into_iter()
            .map(|t| Out {
                ok: true,
                stdout: t.into_bytes(),
                stderr: String::new(),
            })
            .collect();
        self.seq_outs(words, outs)
    }

    /// Like [`Fake::seq`], with full [`Out`] values (for testing a failed call followed by recovery).
    pub fn seq_outs(mut self, words: Vec<&str>, answers: Vec<Out>) -> Fake {
        self.seqs.push((
            words.into_iter().map(String::from).collect(),
            answers,
            AtomicUsize::new(0),
        ));
        self
    }

    /// A device that takes every file Mistel sends: `exec-in` into the temporary folder, its SHA-256 there, the copy
    /// into place (`@@written`, `&& mv`) and the removals; `rules` answer the rest.
    pub fn device(rules: Vec<(Vec<&str>, &str)>) -> Fake {
        let mut all = vec![
            (vec!["exec-in"], ""),
            (vec!["sha256sum"], "{sha256}  /data/local/tmp/file\n"),
            (vec!["@@written"], "@@written\n"),
            (vec!["&& mv "], ""),
            (vec!["rm -f "], ""),
        ];
        all.extend(rules);
        Fake::new(all)
    }

    /// What each call that had input was given, in order.
    pub fn inputs(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|c| {
                c.1.as_ref()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
            })
            .collect()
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
        // ... and the SHA-256 of the last input sent ({sha256}), as `sha256sum` on the device does
        let sha = self
            .calls
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|(_, i)| i.as_ref().map(|b| mncf::signature::sha256_hex(b)))
            .unwrap_or_default();
        // ... and the text last sent ({last_input}), as a file Mistel wrote reads back
        let last = self
            .calls
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|(_, i)| i.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()))
            .unwrap_or_default();
        self.calls
            .lock()
            .unwrap()
            .push((line.clone(), input.map(<[u8]>::to_vec)));
        let from_seq = self
            .seqs
            .iter()
            .find(|(w, _, _)| w.iter().all(|x| line.contains(x.as_str())))
            .map(|(_, a, n)| {
                let i = n.fetch_add(1, Ordering::Relaxed).min(a.len() - 1);
                a[i].clone()
            });
        let found = from_seq.as_ref().or_else(|| {
            self.rules
                .iter()
                .find(|(w, _)| w.iter().all(|x| line.contains(x.as_str())))
                .map(|(_, o)| o)
        });
        found
            .map(|o| Out {
                stdout: String::from_utf8_lossy(&o.stdout)
                    .replace("{id}", &id)
                    .replace("{sha256}", &sha)
                    .replace("{last_input}", &last)
                    .into_bytes(),
                ..o.clone()
            })
            .ok_or_else(|| format!("no made-up answer for: {line}"))
    }
}
