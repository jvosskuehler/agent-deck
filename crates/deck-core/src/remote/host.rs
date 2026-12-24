//! Die Adresse des Servers: `name`, `benutzer@name`, mit `:port`, oder ein Alias aus
//! `~/.ssh/config`. Sie landet als Argument bei `ssh`, darum gelten nur harmlose Zeichen.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Host {
    /// `benutzer@name` bzw. Alias.
    pub dest: String,
    pub port: Option<u16>,
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.port {
            Some(p) => write!(f, "{}:{p}", self.dest),
            None => f.write_str(&self.dest),
        }
    }
}

impl Host {
    pub fn parse(text: &str) -> Result<Host, &'static str> {
        let t = text.trim();
        let t = t.strip_prefix("ssh ").unwrap_or(t).trim();
        let t = t.strip_prefix("ssh://").unwrap_or(t).trim_end_matches('/');
        let (dest, port) = match t.rsplit_once(':') {
            Some((d, p)) => (d, Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or("port")?)),
            None => (t, None),
        };
        let ok = |c: char| c.is_ascii_alphanumeric() || "._-@".contains(c);
        if dest.is_empty() || dest.starts_with(['-', '@']) || dest.ends_with('@') || !dest.chars().all(ok) || dest.matches('@').count() > 1 {
            return Err("host");
        }
        // Ein Name wie `x@-oProxyCommand` wäre für ssh ein Schalter.
        if dest.split('@').any(|p| p.starts_with('-')) {
            return Err("host");
        }
        Ok(Host { dest: dest.to_string(), port })
    }

    /// Ordnername im Spiegel.
    pub fn key(&self) -> String {
        self.to_string().to_lowercase().replace(':', "_")
    }

    /// Argumente für `ssh` vor dem Kommando. `batch`: nie nach etwas fragen.
    pub fn ssh_args(&self, tty: bool, batch: bool) -> Vec<String> {
        let mut v: Vec<String> = vec![if tty { "-tt" } else { "-T" }.into()];
        // Ein toter Server fällt nach 45 s auf, statt das Fenster hängen zu lassen.
        for o in ["ConnectTimeout=10", "ServerAliveInterval=15", "ServerAliveCountMax=3"] {
            v.extend(["-o".into(), o.into()]);
        }
        if batch {
            v.extend(["-o".into(), "BatchMode=yes".into()]);
        }
        if let Some(p) = self.port {
            v.extend(["-p".into(), p.to_string()]);
        }
        v.extend(["--".into(), self.dest.clone()]);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_an_alias_and_a_pasted_ssh_command_are_understood() {
        assert_eq!(Host::parse(" box ").unwrap(), Host { dest: "box".into(), port: None });
        assert_eq!(Host::parse("ssh dev@10.0.0.5:2222").unwrap().to_string(), "dev@10.0.0.5:2222");
        assert_eq!(Host::parse("ssh://dev@box/").unwrap().dest, "dev@box");
        assert_eq!(Host::parse("Dev@Box:22").unwrap().key(), "dev@box_22");
    }

    #[test]
    fn nothing_that_ssh_or_a_shell_could_read_as_more_than_a_name() {
        for bad in ["", "-oProxyCommand=x", "a b", "a;b", "a@-x", "a:0", "a:x", "a@b@c", "$(x)", "@a", "a@"] {
            assert!(Host::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_name_comes_after_the_end_of_the_options() {
        let v = Host::parse("dev@box:2222").unwrap().ssh_args(true, false);
        assert_eq!(v.first().map(String::as_str), Some("-tt"));
        assert_eq!(v[v.len() - 4..], ["-p", "2222", "--", "dev@box"]);
        assert!(!v.contains(&"BatchMode=yes".to_string()));
        assert!(Host::parse("box").unwrap().ssh_args(false, true).contains(&"BatchMode=yes".to_string()));
    }
}
