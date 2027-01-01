use std::fmt;

use prost::Message as _;
use prost::encoding::{DecodeContext, WireType, decode_key, decode_varint, skip_field};
use serde::Deserialize;

use crate::{FromComputer, FromServer, JSON_PROTOCOL, LISTS_MAX_BYTES, PROTOCOL, proto};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Protobuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Text(String),
    Binary(Vec<u8>),
}

#[derive(Debug, Clone, Copy)]
pub enum Received<'a> {
    Text(&'a str),
    Binary(&'a [u8]),
}

#[derive(Debug)]
pub enum Unreadable {
    Json(serde_json::Error),
    Protobuf(prost::DecodeError),
    Field(&'static str),
    LongLists,
}

impl Format {
    pub fn chosen(offered: Option<&str>) -> Self {
        let mut protocols = offered.unwrap_or_default().split(',');
        if protocols.any(|offer| offer.trim().parse() == Ok(PROTOCOL)) {
            Self::Protobuf
        } else {
            Self::Json
        }
    }

    pub fn protocol(self) -> u32 {
        match self {
            Self::Json => JSON_PROTOCOL,
            Self::Protobuf => PROTOCOL,
        }
    }
}

impl Frame {
    pub fn len(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Binary(bytes) => bytes.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Received<'_> {
    pub fn read_hello(self) -> Result<Option<FromComputer>, Unreadable> {
        let message = match self {
            Self::Text(_) => {
                if self.protocol()? != self.format().protocol() {
                    return Ok(None);
                }
                FromComputer::read(self)?
            }
            Self::Binary(bytes) => {
                let sent = FromComputer::decode(bytes)?;
                let Some(proto::from_computer::Message::Hello(hello)) = &sent.message else {
                    return Err(Unreadable::Field("hello"));
                };
                if hello.protocol != self.format().protocol() {
                    return Ok(None);
                }
                sent.try_into()?
            }
        };
        if !matches!(message, FromComputer::Hello { .. }) {
            return Err(Unreadable::Field("hello"));
        }
        Ok(Some(message))
    }

    pub fn format(self) -> Format {
        match self {
            Self::Text(_) => Format::Json,
            Self::Binary(_) => Format::Protobuf,
        }
    }

    pub fn protocol(self) -> Result<u32, Unreadable> {
        #[derive(Deserialize)]
        struct Spoken {
            protocol: u32,
        }

        match self {
            Self::Text(text) => Ok(serde_json::from_str::<Spoken>(text)?.protocol),
            Self::Binary(bytes) => match FromComputer::decode(bytes)?.message {
                Some(proto::from_computer::Message::Hello(hello)) => Ok(hello.protocol),
                _ => Err(Unreadable::Field("hello")),
            },
        }
    }
}

macro_rules! written_and_read {
    ($($message:ident with lists at $lists:expr;)*) => {
        $(impl $message {
            pub fn write(self, format: Format) -> Result<Frame, serde_json::Error> {
                Ok(match format {
                    Format::Json => Frame::Text(serde_json::to_string(&self)?),
                    Format::Protobuf => Frame::Binary(proto::$message::from(self).encode_to_vec()),
                })
            }

            pub fn read(message: Received<'_>) -> Result<Self, Unreadable> {
                match message {
                    Received::Text(text) => Ok(serde_json::from_str(text)?),
                    Received::Binary(bytes) => Self::decode(bytes)?.try_into(),
                }
            }

            fn decode(bytes: &[u8]) -> Result<proto::$message, Unreadable> {
                let lists: &[&[u32]] = &$lists;
                for path in lists {
                    if bytes_at(path, bytes)? > LISTS_MAX_BYTES {
                        return Err(Unreadable::LongLists);
                    }
                }
                Ok(proto::$message::decode(bytes)?)
            }
        })*
    };
}

written_and_read! {
    FromComputer with lists at [&[1], &[2], &[3], &[4, 9]];
    FromServer with lists at [&[3, 9]];
}

fn bytes_at(path: &[u32], mut message: &[u8]) -> Result<usize, Unreadable> {
    let Some((field, rest)) = path.split_first() else {
        return Ok(message.len());
    };
    let mut total = 0;
    while !message.is_empty() {
        let (found, kind) = decode_key(&mut message)?;
        if found != *field || kind != WireType::LengthDelimited {
            skip_field(kind, found, &mut message, DecodeContext::default())?;
            continue;
        }
        let length = usize::try_from(decode_varint(&mut message)?).ok();
        let parts = length.and_then(|length| message.split_at_checked(length));
        let (part, after) = parts.ok_or(Unreadable::Field("length"))?;
        total += bytes_at(rest, part)?;
        message = after;
    }
    Ok(total)
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => write!(f, "the message is not what was expected: {error}"),
            Self::Protobuf(error) => write!(f, "the message is not what was expected: {error}"),
            Self::Field(name) => write!(f, "the message has no known value for {name}"),
            Self::LongLists => f.write_str("the lists in the message are too long"),
        }
    }
}

impl std::error::Error for Unreadable {}

impl From<serde_json::Error> for Unreadable {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<prost::DecodeError> for Unreadable {
    fn from(error: prost::DecodeError) -> Self {
        Self::Protobuf(error)
    }
}
