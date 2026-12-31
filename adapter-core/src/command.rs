//! The commands of the configuration port.

use crate::networks::{InvalidNetwork, Network, Ssid, parse_ssid};

pub const HELP: &str = "\
scan                    list the networks in range
join <ssid> [password]  join a network and remember it
status                  show the connection
known                   list the remembered networks
forget <ssid>           forget a network
help                    show this list
Put \"\" or '' around a name or a password that has spaces.";

#[derive(PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Command {
    Scan,
    Join(Network),
    Status,
    Known,
    Forget(Ssid),
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    UnknownCommand,
    MissingArgument,
    TooManyArguments,
    UnclosedQuote,
    InvalidSsid,
    InvalidPassword,
}

impl ParseError {
    pub fn message(self) -> &'static str {
        match self {
            Self::UnknownCommand => "unknown command, try help",
            Self::MissingArgument => "the network name is missing",
            Self::TooManyArguments => "too many arguments, put quotes around spaces",
            Self::UnclosedQuote => "a quote is not closed",
            Self::InvalidSsid => "a network name has 1 to 32 bytes",
            Self::InvalidPassword => "a password has 8 to 63 bytes, or 64 hexadecimal digits",
        }
    }
}

impl From<InvalidNetwork> for ParseError {
    fn from(error: InvalidNetwork) -> Self {
        match error {
            InvalidNetwork::Ssid => Self::InvalidSsid,
            InvalidNetwork::Password => Self::InvalidPassword,
        }
    }
}

impl Command {
    /// Parses a line. Returns `None` for a line without a command.
    pub fn parse(line: &str) -> Result<Option<Self>, ParseError> {
        let mut words = Words(line);
        let Some(name) = words.next()? else {
            return Ok(None);
        };
        let command = match name {
            "scan" => Self::Scan,
            "join" => {
                let ssid = words.required()?;
                let password = words.next()?;
                Self::Join(Network::new(ssid, password)?)
            }
            "status" => Self::Status,
            "known" => Self::Known,
            "forget" => {
                let ssid = words.required()?;
                Self::Forget(parse_ssid(ssid)?)
            }
            "help" => Self::Help,
            _ => return Err(ParseError::UnknownCommand),
        };
        if words.next()?.is_some() {
            return Err(ParseError::TooManyArguments);
        }
        Ok(Some(command))
    }
}

struct Words<'a>(&'a str);

impl<'a> Words<'a> {
    fn next(&mut self) -> Result<Option<&'a str>, ParseError> {
        let line = self.0.trim_ascii_start();
        let Some(first) = line.chars().next() else {
            return Ok(None);
        };
        let (word, rest) = if let '"' | '\'' = first {
            line[1..]
                .split_once(first)
                .ok_or(ParseError::UnclosedQuote)?
        } else {
            line.split_once(' ').unwrap_or((line, ""))
        };
        self.0 = rest;
        Ok(Some(word))
    }

    fn required(&mut self) -> Result<&'a str, ParseError> {
        let word = self.next()?;
        word.ok_or(ParseError::MissingArgument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(ssid: &str, password: Option<&str>) -> Result<Option<Command>, ParseError> {
        let network = Network::new(ssid, password).unwrap();
        Ok(Some(Command::Join(network)))
    }

    #[test]
    fn commands_without_arguments() {
        assert_eq!(Command::parse("scan"), Ok(Some(Command::Scan)));
        assert_eq!(Command::parse("  status  "), Ok(Some(Command::Status)));
        assert_eq!(Command::parse("known"), Ok(Some(Command::Known)));
        assert_eq!(Command::parse("help"), Ok(Some(Command::Help)));
        assert_eq!(Command::parse("  "), Ok(None));
    }

    #[test]
    fn join_takes_quoted_names_and_passwords() {
        assert_eq!(Command::parse("join phone"), join("phone", None));
        assert_eq!(
            Command::parse("join phone hunter22"),
            join("phone", Some("hunter22"))
        );
        assert_eq!(
            Command::parse("join \"Dave's phone\"  'say \"friend\"'"),
            join("Dave's phone", Some("say \"friend\""))
        );
    }

    #[test]
    fn forget_takes_a_name() {
        let ssid = Ssid::try_from("my phone").unwrap();
        assert_eq!(
            Command::parse("forget 'my phone'"),
            Ok(Some(Command::Forget(ssid)))
        );
    }

    #[test]
    fn bad_lines_name_the_problem() {
        for (line, error) in [
            ("reboot", ParseError::UnknownCommand),
            ("join", ParseError::MissingArgument),
            ("forget", ParseError::MissingArgument),
            ("scan now", ParseError::TooManyArguments),
            ("join my phone password", ParseError::InvalidPassword),
            ("join a password more", ParseError::TooManyArguments),
            ("join \"phone", ParseError::UnclosedQuote),
            ("join ''", ParseError::InvalidSsid),
            ("join phone short", ParseError::InvalidPassword),
        ] {
            assert_eq!(Command::parse(line), Err(error), "{line}");
        }
    }
}
