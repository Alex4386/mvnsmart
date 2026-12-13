/** GPS-related constants shared by the sources and the panel (encoding to NMEA/SiRF/UBX happens in the HLE). */

export const MS_TO_KMH = 3600 / 1000;

/** Mean Earth radius (IUGG), metres. */
export const EARTH_RADIUS_M = 6_371_008.8;

/** Default simulator position: Seoul City Hall. */
export const SEOUL_CITY_HALL = { lat: 37.5663, lon: 126.9779 } as const;

/** How often the shell reports a fix to the worker (receivers output 1 Hz). */
export const GPS_INTERVAL_MS = 1000;
