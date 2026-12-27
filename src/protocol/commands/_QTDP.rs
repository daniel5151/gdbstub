use super::prelude::*;
use crate::target::ext::tracepoints::Tracepoint;

#[derive(Debug)]
#[allow(clippy::upper_case_acronyms)]
pub enum QTDP<'a> {
    Create(CreateTDP<'a>),
    Extend(ExtendTDP<'a>),
}

#[derive(Debug)]
pub struct CreateTDP<'a> {
    pub number: Tracepoint,
    pub addr: &'a [u8],
    pub enable: bool,
    pub step: u64,
    pub pass: u64,
    pub unsupported_option: Option<u8>,
    pub more: bool,
}

#[derive(Debug)]
pub struct ExtendTDP<'a> {
    pub number: Tracepoint,
    pub addr: &'a [u8],
    pub actions: &'a mut [u8],
}

impl<'a> ParseCommand<'a> for QTDP<'a> {
    #[inline(always)]
    fn from_packet(buf: PacketBuf<'a>) -> Option<Self> {
        let body = buf.into_body();
        match body {
            [b'-', actions @ ..] => {
                let mut params = actions.splitn_on_mut(4, b':');
                let number = Tracepoint(params.next_hex()?);
                let addr = params.next_hex_buf()?;
                let actions = params.next()?;
                Some(QTDP::Extend(ExtendTDP {
                    number,
                    addr,
                    actions,
                }))
            }
            tracepoint => {
                // Strip off the trailing '-' that indicates if there will be
                // more packets after this
                let (tracepoint, more) = match tracepoint {
                    [rest @ .., b'-'] => (rest, true),
                    x => (x, false),
                };
                let mut params = tracepoint.splitn_on_mut(6, b':');
                let n = Tracepoint(params.next_hex()?);
                let addr = params.next_hex_buf()?;
                let ena = params.next()?;
                let step = params.next_hex()?;
                let pass = params.next_hex()?;
                // TODO: parse `F` fast tracepoint options
                // TODO: parse `X` tracepoint conditions
                let options = params.next();
                let unsupported_option = match options {
                    Some([b'F', ..]) => {
                        /* TODO: fast tracepoints support */
                        Some(b'F')
                    }
                    Some([b'S']) => {
                        /* TODO: static tracepoint support */
                        Some(b'S')
                    }
                    Some([b'X', ..]) => {
                        /* TODO: trace conditions support */
                        Some(b'X')
                    }
                    Some(_) => {
                        /* invalid option */
                        return None;
                    }
                    None => None,
                };
                Some(QTDP::Create(CreateTDP {
                    number: n,
                    addr,
                    enable: match ena {
                        [b'E'] => Some(true),
                        [b'D'] => Some(false),
                        _ => None,
                    }?,
                    step,
                    pass,
                    more,
                    unsupported_option,
                }))
            }
        }
    }
}
