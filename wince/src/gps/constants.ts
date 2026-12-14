/** GPS-related constants shared by the sources and the panel (encoding to NMEA/SiRF/UBX happens in the HLE). */

export const MS_TO_KMH = 3600 / 1000;

/** Mean Earth radius (IUGG), metres. */
export const EARTH_RADIUS_M = 6_371_008.8;

/** Default simulator position: Seoul City Hall. */
export const SEOUL_CITY_HALL = { lat: 37.5663, lon: 126.9779 } as const;

/** How often the shell reports a fix to the worker (receivers output 1 Hz). */
export const GPS_INTERVAL_MS = 1000;

/** ICE servers for the remote GPS link (WebRTC): Google's public STUN servers find each side's public address. */
export const RTC_ICE_SERVERS: RTCIceServer[] = [{ urls: ['stun:stun.l.google.com:19302', 'stun:stun1.l.google.com:19302'] }];

/** Codes carry the whole SDP (no trickle ICE): candidate gathering is cut off after this long. */
export const ICE_GATHER_TIMEOUT_MS = 4000;

/** URL hash key of the sender page: `#gps-send=<offer code>`. */
export const REMOTE_GPS_HASH = 'gps-send';

/** Data channel label of the remote GPS link. */
export const REMOTE_GPS_CHANNEL = 'gps';

/** How often the sender repeats its last position, so the receiver's fix does not go stale while standing still. */
export const REMOTE_RESEND_MS = 1000;

/**
 * Automatic pairing: the two pages swap their link codes through a public MQTT broker (EMQX's free one), end-to-end
 * encrypted with a key that only the QR code carries. Once the WebRTC link is up the broker is no longer used.
 */
export const PAIR_BROKER_URL = 'wss://broker.emqx.io:8084/mqtt';

/** Topic root of the pairing rooms: `<root>/<room id>/<side>`. */
export const PAIR_TOPIC_ROOT = 'wce-gps-pair';

/** MQTT keep-alive of the pairing connection, seconds. */
export const PAIR_KEEPALIVE_S = 60;

/** How long to wait for the broker before falling back to codes by hand. */
export const PAIR_CONNECT_TIMEOUT_MS = 8000;

/** How often the phone repeats its hello until the emulator page answers with its offer. */
export const PAIR_HELLO_MS = 2000;

/** Bytes of the random room id and of the AES-GCM key in a pairing code. */
export const PAIR_ROOM_BYTES = 16;
export const PAIR_KEY_BYTES = 16;

/** AES-GCM nonce size, bytes (NIST SP 800-38D recommends 96 bits). */
export const PAIR_IV_BYTES = 12;
