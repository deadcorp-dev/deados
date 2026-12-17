//! Single diagnostic exchange on the already selected 2.4 GHz BSS.
//! A successful result lasts only until the controller is stopped.
use super::{Authentication, Error, KeyWatch, asynchronous, auth, calibration, check_status, rx};
use deados_protection::wpa2::Station;

struct Pending {
    ticket: u32,
    slot: u8,
    final_reply: bool,
    earlier: usize,
}

// Hold at most one peer message across a Q0 completion. The peer can
// respond over the air before the firmware has published our TX status.
#[derive(Default)]
struct Exchange {
    next: u8,
    pending: Option<Pending>,
    failed: Option<u8>,
    sent_second: bool,
}

impl Exchange {
    fn send(
        &mut self,
        io: &mut impl calibration::Transport,
        batch: &rx::Batch,
        station: &mut Station,
        frame: &[u8],
    ) -> Result<(), Error> {
        if self.pending.is_some() || self.next >= 4 {
            return Ok(());
        }
        let mut reply = [0; 153];
        let Some((ticket, len)) = station.reply(frame, &mut reply) else {
            return Ok(());
        };
        let slot = 2 + self.next;
        let result = calibration::submit_key(io, batch, slot, &reply[..len]);
        deados_protection::clear(&mut reply);
        if let Err(error) = result {
            station.complete(ticket, false);
            return Err(error);
        }
        self.next += 1;
        self.pending = Some(Pending {
            ticket,
            slot,
            final_reply: len == 131,
            earlier: result?,
        });
        Ok(())
    }

    fn timeout(&self, aid: u16) -> Authentication {
        if let Some(tx) = &self.pending {
            Authentication::KeyTxTimeout(tx.slot)
        } else if let Some(status) = self.failed {
            Authentication::KeyTxFailed(status)
        } else if self.sent_second {
            Authentication::KeyTimeout(aid)
        } else {
            Authentication::NoFirstKey(aid)
        }
    }
}

pub(super) fn run(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    packet: &mut [u8; 4096],
    watch: &mut KeyWatch,
    mut station: Station,
    aid: u16,
) -> Result<Authentication, Error> {
    let mut exchange = Exchange::default();
    let mut early = [0; 32 + 99 + 256 + 8];
    let mut used = 0;
    let start = io.micros();
    if watch.len != 0 {
        exchange.send(io, batch, &mut station, &watch.first[..watch.len])?;
    }
    for _ in 0..22_000 {
        check_status(io)?;
        for _ in 0..16 {
            let Some(len) = batch.receive_packet(io, packet)? else {
                break;
            };
            let event = &packet[4..4 + len];
            let message = watch.rx.key(event);
            if let Some(tx) = &mut exchange.pending
                && tx.earlier != 0
            {
                tx.earlier -= 1;
                if !asynchronous(&packet[..4 + len]) {
                    return Err(Error::ReceiverSetup);
                }
                continue;
            }
            if event[0] == 0x1c {
                let Some(tx) = exchange.pending.take() else {
                    return Err(Error::ReceiverSetup);
                };
                let result =
                    auth::completion(event, tx.slot, [8, 1]).ok_or(Error::ReceiverSetup)?;
                if !station.complete(tx.ticket, result.is_ok()) {
                    return Err(Error::ReceiverSetup);
                }
                check_status(io)?;
                exchange.failed = result.err();
                if result.is_ok() {
                    if tx.final_reply {
                        let data = station.into_data().ok_or(Error::ReceiverSetup)?;
                        let now = io.micros();
                        let target = io.target().ok_or(Error::ReceiverConfig)?;
                        if target.retain {
                            let ap = target.first.as_ref().ok_or(Error::ReceiverConfig)?;
                            target.peer = Some(super::Peer::new(
                                &watch.rx,
                                ap.interval,
                                aid,
                                data,
                                now,
                                tx.slot + 1,
                            ));
                        }
                        return Ok(Authentication::Handshake(aid));
                    }
                    exchange.sent_second = true;
                }
                if used != 0 && exchange.sent_second {
                    exchange.send(io, batch, &mut station, &early[..used])?;
                }
                used = 0;
            } else if !asynchronous(&packet[..4 + len]) {
                return Err(Error::ReceiverPending(event[0]));
            } else if let Some((frame, third)) = message {
                if let Some(tx) = &exchange.pending {
                    if third && !tx.final_reply && used == 0 && frame.len() <= early.len() {
                        used = frame.len();
                        early[..used].copy_from_slice(frame);
                    }
                } else if !third || exchange.sent_second {
                    exchange.send(io, batch, &mut station, frame)?;
                }
            }
        }
        if io.micros().wrapping_sub(start) >= 2_000_000
            || (exchange.next == 4 && exchange.pending.is_none())
        {
            break;
        }
        io.delay_us(100);
    }
    check_status(io)?;
    Ok(exchange.timeout(aid))
}
