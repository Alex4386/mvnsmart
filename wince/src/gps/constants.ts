/** NMEA 0183 and GPS-related constants shared by the generator, parser and sources. */

/** Talker ID for a GPS-only receiver. */
export const NMEA_TALKER = 'GP';
export const NMEA_EOL = '\r\n';

/** 1 international knot = 1852 m / 3600 s. */
export const METERS_PER_NAUTICAL_MILE = 1852;
export const SECONDS_PER_HOUR = 3600;
export const MS_TO_KNOTS = SECONDS_PER_HOUR / METERS_PER_NAUTICAL_MILE;
export const MS_TO_KMH = SECONDS_PER_HOUR / 1000;

/** Mean Earth radius (IUGG), metres. */
export const EARTH_RADIUS_M = 6_371_008.8;

/** GGA fix quality field. */
export const GGA_QUALITY_INVALID = 0;
export const GGA_QUALITY_GPS = 1;

/** GSA fix type field. */
export const GSA_FIX_NONE = 1;
export const GSA_FIX_2D = 2;
export const GSA_FIX_3D = 3;

/** GSA carries at most 12 PRNs, GSV 4 satellites per sentence. */
export const GSA_MAX_PRNS = 12;
export const GSV_SATS_PER_SENTENCE = 4;

/** Satellites reported when the fix does not say. */
export const DEFAULT_SATELLITES = 8;

/**
 * User equivalent range error used to turn a horizontal accuracy (metres, ~1 sigma) into an HDOP:
 * accuracy ≈ HDOP × UERE. Typical civilian single-frequency value.
 */
export const UERE_M = 5;
export const HDOP_MIN = 0.5;
export const HDOP_MAX = 99.9;
/** HDOP reported when the fix has no accuracy. */
export const HDOP_DEFAULT = 1.0;
/** Ratios used to invent PDOP/VDOP from HDOP (VDOP is typically ~1.5x HDOP). */
export const VDOP_PER_HDOP = 1.5;

/** Default simulator position: Seoul City Hall. */
export const SEOUL_CITY_HALL = { lat: 37.5663, lon: 126.9779 } as const;

/** How often the shell feeds NMEA to the worker. */
export const NMEA_INTERVAL_MS = 1000;
