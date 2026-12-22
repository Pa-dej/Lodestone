use std::time::Duration;
use windows::{
    Win32::{Foundation::*, Graphics::Direct3D11::*},
    core::{HRESULT, Interface, Result},
};

/// One asynchronous GPU sample every four frames. If the GPU falls behind,
/// wait for the outstanding measurement instead of blocking or growing a queue.
pub(super) struct GpuTimer {
    disjoint: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
    pending: bool,
    skip_frames: u8,
    total_seconds: f64,
    samples: u32,
}

impl GpuTimer {
    pub(super) fn new(device: &ID3D11Device) -> Result<Self> {
        let query = |kind| {
            let desc = D3D11_QUERY_DESC {
                Query: kind,
                MiscFlags: 0,
            };
            let mut query = None;
            unsafe { device.CreateQuery(&desc, Some(&mut query))? };
            query.ok_or_else(|| windows::core::Error::from(E_FAIL))
        };
        Ok(Self {
            disjoint: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: query(D3D11_QUERY_TIMESTAMP)?,
            end: query(D3D11_QUERY_TIMESTAMP)?,
            pending: false,
            skip_frames: 0,
            total_seconds: 0.,
            samples: 0,
        })
    }

    pub(super) fn begin_frame(&mut self, context: &ID3D11DeviceContext) -> bool {
        if self.skip_frames > 0 {
            self.skip_frames -= 1;
            return false;
        }
        self.poll(context);
        if self.pending {
            return false;
        }
        unsafe {
            context.Begin(&self.disjoint);
            context.End(&self.start);
        }
        true
    }

    pub(super) fn end_frame(&mut self, context: &ID3D11DeviceContext) {
        unsafe {
            context.End(&self.end);
            context.End(&self.disjoint);
        }
        self.pending = true;
        self.skip_frames = 3;
    }

    pub(super) fn take_average(&mut self, context: &ID3D11DeviceContext) -> Option<Duration> {
        self.poll(context);
        // Measure the first frame of each interval even in a mostly idle window.
        self.skip_frames = 0;
        let samples = std::mem::take(&mut self.samples);
        let seconds = std::mem::take(&mut self.total_seconds);
        (samples != 0).then(|| Duration::from_secs_f64(seconds / f64::from(samples)))
    }

    fn poll(&mut self, context: &ID3D11DeviceContext) {
        if !self.pending {
            return;
        }
        let read = || -> std::result::Result<Option<f64>, HRESULT> {
            let Some(disjoint) =
                query_data::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(context, &self.disjoint)?
            else {
                return Ok(None);
            };
            if disjoint.Disjoint.as_bool() || disjoint.Frequency == 0 {
                return Ok(Some(0.));
            }
            let Some(start) = query_data::<u64>(context, &self.start)? else {
                return Ok(None);
            };
            let Some(end) = query_data::<u64>(context, &self.end)? else {
                return Ok(None);
            };
            Ok(Some(
                end.saturating_sub(start) as f64 / disjoint.Frequency as f64,
            ))
        };
        match read() {
            Ok(None) => {}
            Ok(Some(seconds)) => {
                self.pending = false;
                if seconds > 0. {
                    self.total_seconds += seconds;
                    self.samples += 1;
                }
            }
            Err(_) => self.pending = false,
        }
    }
}

fn query_data<T: Default>(
    context: &ID3D11DeviceContext,
    query: &ID3D11Query,
) -> std::result::Result<Option<T>, HRESULT> {
    let mut data = T::default();
    // The generated binding maps both S_OK and S_FALSE to Ok. Only S_OK initializes data.
    let status = unsafe {
        (context.vtable().GetData)(
            context.as_raw(),
            query.as_raw(),
            (&mut data as *mut T).cast(),
            std::mem::size_of::<T>() as u32,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    };
    match status {
        S_OK => Ok(Some(data)),
        S_FALSE => Ok(None),
        _ => Err(status),
    }
}
