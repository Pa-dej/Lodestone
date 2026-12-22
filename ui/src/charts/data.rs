use super::{BROWSERS, CHANNELS, DESKTOP, MOBILE, REGIONS};
use crate::motion::Blend;
pub const VISITOR_GOAL: f32 = 1800.;

#[derive(Clone, Copy, PartialEq)]
pub struct ChartData {
    pub desktop: [f32; 6],
    pub mobile: [f32; 6],
    pub browsers: [f32; 5],
    pub histogram: [f32; 6],
    pub channels: [f32; 4],
    pub regions: [f32; 4],
    pub desktop_shares: [f32; 3],
    pub tasks: f32,
    pub goal_visitors: f32,
    pub device_visitors: [f32; 2],
}

impl Default for ChartData {
    fn default() -> Self {
        Self {
            desktop: DESKTOP.map(|value| value as f32),
            mobile: MOBILE.map(|value| value as f32),
            browsers: BROWSERS.map(|(_, value)| value as f32),
            histogram: [7., 17., 29., 22., 13., 5.],
            channels: CHANNELS.map(|(_, value)| value as f32),
            regions: REGIONS.map(|(_, value)| value as f32),
            desktop_shares: [38., 56., 25.],
            tasks: 74.,
            goal_visitors: 1260.,
            device_visitors: [1260., 570.],
        }
    }
}

impl ChartData {
    pub fn device_totals(self) -> [f32; 6] {
        std::array::from_fn(|index| self.desktop[index] + self.mobile[index])
    }
}

impl Blend for ChartData {
    fn blend(self, target: Self, t: f32) -> Self {
        fn series<const N: usize>(from: [f32; N], to: [f32; N], t: f32) -> [f32; N] {
            std::array::from_fn(|index| from[index].blend(to[index], t))
        }

        Self {
            desktop: series(self.desktop, target.desktop, t),
            mobile: series(self.mobile, target.mobile, t),
            browsers: series(self.browsers, target.browsers, t),
            histogram: series(self.histogram, target.histogram, t),
            channels: series(self.channels, target.channels, t),
            regions: series(self.regions, target.regions, t),
            desktop_shares: series(self.desktop_shares, target.desktop_shares, t),
            tasks: self.tasks.blend(target.tasks, t),
            goal_visitors: self.goal_visitors.blend(target.goal_visitors, t),
            device_visitors: series(self.device_visitors, target.device_visitors, t),
        }
    }
}
