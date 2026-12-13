/** Archive formats: signatures and record layouts (zip: PKWARE APPNOTE.TXT 6.3.x; tar: POSIX ustar). */

/** Zip record signatures (little-endian u32). */
export const ZIP_LOCAL_SIG = 0x04034b50;
export const ZIP_CENTRAL_SIG = 0x02014b50;
export const ZIP_EOCD_SIG = 0x06054b50;
export const ZIP64_EOCD_SIG = 0x06064b50;
export const ZIP64_LOCATOR_SIG = 0x07064b50;

/** Fixed record sizes. */
export const ZIP_LOCAL_HEADER_SIZE = 30;
export const ZIP_CENTRAL_HEADER_SIZE = 46;
export const ZIP_EOCD_SIZE = 22;
export const ZIP64_LOCATOR_SIZE = 20;
export const ZIP64_EOCD_MIN_SIZE = 56;
/** The EOCD comment is at most 65535 bytes, so the EOCD starts within this many bytes of the end. */
export const ZIP_EOCD_SEARCH = ZIP_EOCD_SIZE + 0xffff;

/** Field values meaning "see the ZIP64 extra field". */
export const ZIP_U16_MAX = 0xffff;
export const ZIP_U32_MAX = 0xffffffff;

/** Extra field header ids. */
export const ZIP_EXTRA_ZIP64 = 0x0001;
/** Info-ZIP Unicode Path extra field ("up"). */
export const ZIP_EXTRA_UNICODE_PATH = 0x7075;

/** General purpose bit flags. */
export const ZIP_FLAG_ENCRYPTED = 0x0001;
export const ZIP_FLAG_UTF8 = 0x0800;

/** Compression methods. */
export const ZIP_METHOD_STORED = 0;
export const ZIP_METHOD_DEFLATE = 8;
/** WinZip AES encryption marker method. */
export const ZIP_METHOD_AES = 99;

/** MS-DOS date/time (as stored in zip headers): epoch year. */
export const DOS_EPOCH_YEAR = 1980;

/** 7z signature: '7', 'z', BC, AF, 27, 1C. */
export const SEVENZIP_MAGIC = [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c];
/** Zip starts with a local header ("PK\3\4") or, when empty, the EOCD ("PK\5\6"). */
export const ZIP_MAGIC_LOCAL = [0x50, 0x4b, 0x03, 0x04];
export const ZIP_MAGIC_EMPTY = [0x50, 0x4b, 0x05, 0x06];

/** tar: 512-byte blocks; header field offsets and lengths. */
export const TAR_BLOCK = 512;
export const TAR_NAME_OFFSET = 0;
export const TAR_NAME_LEN = 100;
export const TAR_SIZE_OFFSET = 124;
export const TAR_SIZE_LEN = 12;
export const TAR_MTIME_OFFSET = 136;
export const TAR_MTIME_LEN = 12;
export const TAR_TYPE_OFFSET = 156;
export const TAR_MAGIC_OFFSET = 257;
export const TAR_PREFIX_OFFSET = 345;
export const TAR_PREFIX_LEN = 155;
/** "ustar" at TAR_MAGIC_OFFSET. */
export const TAR_MAGIC = [0x75, 0x73, 0x74, 0x61, 0x72];
/** Type flags. */
export const TAR_TYPE_FILE = '0';
export const TAR_TYPE_FILE_OLD = '\0';
export const TAR_TYPE_CONTIGUOUS = '7';
export const TAR_TYPE_DIR = '5';
export const TAR_TYPE_GNU_LONGNAME = 'L';
export const TAR_TYPE_PAX = 'x';
export const TAR_TYPE_PAX_GLOBAL = 'g';

/** Bytes read from the start of a file/URL to sniff its format. */
export const SNIFF_BYTES = 512;

/** Parallel DecompressionStreams while expanding deflated zip entries. */
export const INFLATE_CONCURRENCY = 4;
/** Parallel local-header reads while resolving zip entry data offsets. */
export const HEADER_READ_CONCURRENCY = 16;
/** Inflated output is gathered into Blob parts of about this size. */
export const BLOB_PART_BYTES = 8 * 1024 * 1024;
/** Progress is reported every this many entries. */
export const ARCHIVE_PROGRESS_EVERY = 25;

/** Entries ignored when mounting (macOS archive metadata). */
export const IGNORED_DIR_PREFIX = '__MACOSX/';
export const IGNORED_FILE_NAME = '.DS_Store';

/** HTTP. */
export const HTTP_OK = 200;
export const HTTP_PARTIAL_CONTENT = 206;
/** Tail fetched from a URL to find the EOCD (the whole EOCD search window plus the ZIP64 locator). */
export const URL_TAIL_BYTES = ZIP_EOCD_SEARCH + ZIP64_LOCATOR_SIZE;
