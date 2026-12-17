//! DirectCompute 4.1 on the explicitly requested D3D11 test profile.
use super::*;

pub(in crate::graphics) const WORDS: usize = 512;
const BYTES: u32 = (WORDS * size_of::<u32>()) as u32;

pub(in crate::graphics) fn compute(report: &mut Report) -> TestResult<()> {
    let (gpu, _) = Device::create(Api::Compute, None, &mut report.renderer)?;
    let d = &gpu.device;
    let c = gpu.ctx();
    let mut advertised = 0i32;
    // D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS is independent of whether
    // this particular shader executes successfully on a diagnostic device.
    check("CheckFeatureSupport", unsafe {
        method!(d,33,(u32,*mut i32,u32)->i32)(d.0, 4, &mut advertised, 4)
    })?;
    let shader = gpu.shader(Stage::Compute, include_bytes!("compute.dxbc"))?;
    let mut input: [u32; WORDS] =
        core::array::from_fn(|i| 0xf0000007u32.wrapping_mul(i as u32 + 1));
    let source = gpu.buffer(BYTES, 8, true, Some(&input))?;
    let target = gpu.buffer(BYTES, 0x80, true, None)?;
    let read = gpu.buffer(BYTES, 0, false, None)?;
    let srv = gpu.view(&source, View::Input)?;
    let uav = gpu.view(&target, View::Output)?;
    // Each run changes every input word so stale output cannot validate.
    // Time dispatch, staging copy, map and unmap. The upload, bindings and
    // CPU comparison are outside the measured interval.
    let execute =
        |input: &[u32; WORDS], timing: Option<&mut super::super::Timing>| -> TestResult<usize> {
            unsafe {
                method!(c,48,(Handle,u32,*const c_void,*const u32,u32,u32)->())(
                    c.0,
                    source.0,
                    0,
                    null(),
                    input.as_ptr(),
                    0,
                    0,
                );
                method!(c,69,(Handle,*const Handle,u32)->())(c.0, shader.0, null(), 0);
                method!(c,67,(u32,u32,*const Handle)->())(c.0, 0, 1, &srv.0);
                method!(c,68,(u32,u32,*const Handle,*const u32)->())(c.0, 0, 1, &uav.0, null());
            }
            let mut output = [0u32; WORDS];
            let mut invoke = || {
                unsafe {
                    method!(c,41,(u32,u32,u32)->())(c.0, WORDS as u32 / 8, 1, 1);
                }
                gpu.clear();
                gpu.status()?;
                gpu.read(&read, &target, |mapped| {
                    // The staging resource has BYTES bytes and remains mapped for this copy.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            mapped.data,
                            output.as_mut_ptr().cast(),
                            BYTES as usize,
                        );
                    }
                    Ok(())
                })
            };
            if let Some(t) = timing {
                t.measure(invoke)?;
            } else {
                invoke()?;
            }
            Ok(input
                .iter()
                .enumerate()
                .filter(|&(i, x)| output[i] == (x.wrapping_mul(17).wrapping_add(91) ^ i as u32))
                .count())
        };
    let matches = execute(&input, None)?;
    report.compute = Some((matches, advertised != 0));
    if matches != WORDS {
        return Err("Compute readback mismatch".into());
    }
    if let Some(t) = report.timing.as_mut() {
        report.timed_activity = evidence::Activity::snapshot();
        let mut verified = 0;
        report.compute = Some((verified, advertised != 0));
        for _ in 0..super::super::COUNT {
            for x in &mut input {
                *x = x.wrapping_add(1);
            }
            let matches = execute(&input, Some(t))?;
            verified += matches;
            report.compute = Some((verified, advertised != 0));
            if matches != WORDS {
                return Err(format!("Mismatch on dispatch {}", t.len));
            }
        }
    }
    Ok(())
}
