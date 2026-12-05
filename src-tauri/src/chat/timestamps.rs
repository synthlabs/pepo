use super::timeline::ChatTimelineEntry;
use crate::types::{ChatSettings, TimestampStyle};
use icu_calendar::{Date, Gregorian};
use icu_datetime::fieldsets::{zone, Combo, T};
use icu_datetime::preferences::HourCycle;
use icu_datetime::{
    DateTimeFormatterLoadError, DateTimeFormatterPreferences, FixedCalendarDateTimeFormatter,
    NoCalendarFormatter,
};
use icu_locale_core::extensions::unicode::key;
use icu_locale_core::{locale, Locale};
use icu_time::zone::{IanaParser, UtcOffset, ZoneNameTimestamp};
use icu_time::{Time, TimeZone as IcuTimeZone, ZonedDateTime};
use jiff::{tz::TimeZone, Timestamp};
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct ChatTimestampFormat {
    pub locale: String,
    pub style: TimestampStyle,
    pub time_zone_revision: u32,
}

#[derive(Serialize, specta::Type)]
pub struct ChatTimestampBatch {
    pub format: ChatTimestampFormat,
    pub labels: Vec<String>,
}

enum ClockFormatter {
    Time(Box<NoCalendarFormatter<T>>),
    Long(Box<FixedCalendarDateTimeFormatter<Gregorian, Combo<T, zone::SpecificShort>>>),
    Full(Box<FixedCalendarDateTimeFormatter<Gregorian, Combo<T, zone::SpecificLong>>>),
}

impl ClockFormatter {
    fn new(locale: &str, style: TimestampStyle) -> Self {
        let locale = locale.parse::<Locale>().unwrap_or(locale!("en"));
        let mut preferences = DateTimeFormatterPreferences::from(&locale);
        if locale
            .extensions
            .unicode
            .keywords
            .get(&key!("hc"))
            .is_some_and(|value| value.to_string() == "h24")
        {
            preferences.hour_cycle = Some(HourCycle::H23);
        }
        Self::try_new(preferences, style).unwrap_or_else(|_| {
            Self::try_new(locale!("en").into(), style).expect("English timestamp data is bundled")
        })
    }

    fn try_new(
        preferences: DateTimeFormatterPreferences,
        style: TimestampStyle,
    ) -> Result<Self, DateTimeFormatterLoadError> {
        Ok(match style {
            TimestampStyle::Short => Self::Time(Box::new(NoCalendarFormatter::try_new(
                preferences,
                T::hm(),
            )?)),
            TimestampStyle::Medium => Self::Time(Box::new(NoCalendarFormatter::try_new(
                preferences,
                T::hms(),
            )?)),
            TimestampStyle::Long => Self::Long(Box::new(FixedCalendarDateTimeFormatter::try_new(
                preferences,
                T::hms().with_zone(zone::SpecificShort),
            )?)),
            TimestampStyle::Full => Self::Full(Box::new(FixedCalendarDateTimeFormatter::try_new(
                preferences,
                T::hms().with_zone(zone::SpecificLong),
            )?)),
        })
    }
}

pub(super) struct TimestampFormatter {
    pub format: ChatTimestampFormat,
    pub generation: u64,
    zone: TimeZone,
    zone_id: IcuTimeZone,
    clock: ClockFormatter,
}

impl TimestampFormatter {
    fn new(format: ChatTimestampFormat, generation: u64, zone: TimeZone) -> Self {
        let zone_id = zone
            .iana_name()
            .map_or(IcuTimeZone::UNKNOWN, |name| IanaParser::new().parse(name));
        let clock = ClockFormatter::new(&format.locale, format.style);
        Self {
            format,
            generation,
            zone,
            zone_id,
            clock,
        }
    }

    pub fn label(&self, raw: &str) -> String {
        let Ok(instant) = raw.parse::<Timestamp>() else {
            return "Invalid Date".into();
        };
        let zoned = instant.to_zoned_datetime(self.zone.clone());
        let Ok(time) = Time::try_new(
            zoned.hour() as u8,
            zoned.minute() as u8,
            zoned.second() as u8,
            0,
        ) else {
            return "Invalid Date".into();
        };
        if let ClockFormatter::Time(clock) = &self.clock {
            return clock.format(&time).to_string();
        }
        let offset = UtcOffset::try_from_seconds(zoned.offset().seconds()).ok();
        let Ok(date) =
            Date::try_new_gregorian(zoned.year().into(), zoned.month() as u8, zoned.day() as u8)
        else {
            return "Invalid Date".into();
        };
        let time = ZonedDateTime {
            date,
            time,
            zone: self.zone_id.with_offset(offset).with_zone_name_timestamp(
                ZoneNameTimestamp::from_epoch_seconds(instant.as_second()),
            ),
        };
        match &self.clock {
            ClockFormatter::Time(_) => unreachable!(),
            ClockFormatter::Long(clock) => clock.format(&time).to_string(),
            ClockFormatter::Full(clock) => clock.format(&time).to_string(),
        }
    }

    pub fn label_entry(&self, entry: &mut ChatTimelineEntry) {
        if entry.timestamp_generation() != self.generation {
            entry.set_timestamp_label(self.label(entry.timestamp()), self.generation);
        }
    }
}

struct Formatters {
    active: Arc<TimestampFormatter>,
    preview: Option<Arc<TimestampFormatter>>,
}

pub(super) struct TimestampLabels(Mutex<Formatters>);

impl TimestampLabels {
    pub fn new(settings: &ChatSettings) -> Self {
        Self(Mutex::new(Formatters {
            active: Arc::new(TimestampFormatter::new(
                ChatTimestampFormat {
                    locale: settings.timestamp_locale.trim().to_owned(),
                    style: settings.timestamp_style,
                    time_zone_revision: 0,
                },
                1,
                TimeZone::system(),
            )),
            preview: None,
        }))
    }

    pub fn current(&self) -> Arc<TimestampFormatter> {
        self.0.lock().unwrap().active.clone()
    }

    pub fn configure(&self, settings: &ChatSettings) -> Option<Arc<TimestampFormatter>> {
        let mut formats = self.0.lock().unwrap();
        let locale = settings.timestamp_locale.trim();
        let style = settings.timestamp_style;
        if formats.active.format.locale == locale && formats.active.format.style == style {
            return None;
        }
        let format = ChatTimestampFormat {
            locale: locale.into(),
            style,
            time_zone_revision: formats.active.format.time_zone_revision,
        };
        let generation = formats.active.generation + 1;
        let zone = formats.active.zone.clone();
        formats.active = Arc::new(TimestampFormatter::new(format, generation, zone));
        Some(formats.active.clone())
    }

    pub fn refresh_time_zone(&self) -> Option<Arc<TimestampFormatter>> {
        let zone = TimeZone::try_system().ok()?;
        let mut formats = self.0.lock().unwrap();
        if formats.active.zone == zone {
            return None;
        }
        let mut format = formats.active.format.clone();
        format.time_zone_revision += 1;
        let generation = formats.active.generation + 1;
        formats.active = Arc::new(TimestampFormatter::new(format, generation, zone));
        formats.preview = None;
        Some(formats.active.clone())
    }

    pub fn batch(
        &self,
        locale: String,
        style: TimestampStyle,
        timestamps: Vec<String>,
    ) -> ChatTimestampBatch {
        let formatter = {
            let mut formats = self.0.lock().unwrap();
            let format = ChatTimestampFormat {
                locale,
                style,
                time_zone_revision: formats.active.format.time_zone_revision,
            };
            if formats.active.format == format {
                formats.active.clone()
            } else if let Some(preview) = formats
                .preview
                .as_ref()
                .filter(|preview| preview.format == format)
            {
                preview.clone()
            } else {
                let preview = Arc::new(TimestampFormatter::new(
                    format,
                    0,
                    formats.active.zone.clone(),
                ));
                formats.preview = Some(preview.clone());
                preview
            }
        };
        ChatTimestampBatch {
            format: formatter.format.clone(),
            labels: timestamps
                .iter()
                .map(|timestamp| formatter.label(timestamp))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formatter(locale: &str, style: TimestampStyle, zone: &str) -> TimestampFormatter {
        TimestampFormatter::new(
            ChatTimestampFormat {
                locale: locale.into(),
                style,
                time_zone_revision: 0,
            },
            1,
            TimeZone::get(zone).unwrap(),
        )
    }

    #[test]
    fn labels_preserve_locale_digits_and_hour_cycles() {
        let raw = "2026-04-01T00:15:36.123Z";
        assert_eq!(
            formatter("en-GB", TimestampStyle::Short, "UTC").label(raw),
            "00:15"
        );
        assert_eq!(
            formatter("en-GB-u-hc-h24", TimestampStyle::Medium, "UTC").label(raw),
            "00:15:36"
        );
        assert_eq!(
            formatter("en-GB-u-hc-h23-nu-arab", TimestampStyle::Short, "UTC").label(raw),
            "٠٠:١٥"
        );
        let twelve_hour = formatter("en-US-u-hc-h12", TimestampStyle::Short, "UTC").label(raw);
        assert!(twelve_hour.starts_with("12:15") && twelve_hour.ends_with("AM"));
    }

    #[test]
    fn zone_style_uses_the_offset_at_the_instant() {
        let summer = "2026-07-01T17:15:36Z";
        let winter = "2026-01-01T17:15:36Z";
        let long = formatter("en-US", TimestampStyle::Long, "America/Los_Angeles");
        assert!(long.label(summer).starts_with("10:15:36") && long.label(summer).ends_with("PDT"));
        assert!(long.label(winter).starts_with("9:15:36") && long.label(winter).ends_with("PST"));
        let full = formatter("en-US", TimestampStyle::Full, "America/Los_Angeles");
        assert!(full.label(summer).ends_with("Pacific Daylight Time"));
        assert!(full.label(winter).ends_with("Pacific Standard Time"));
    }
}
