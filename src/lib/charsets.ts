/**
 * Terminal charset choices offered in the server dialogs. Values are labels
 * accepted by encoding_rs (the backend normalizes them to canonical names).
 */
export const CHARSET_OPTIONS = [
  { value: 'utf-8', label: 'UTF-8 (default)' },
  { value: 'gbk', label: 'GBK (简体中文)' },
  { value: 'gb18030', label: 'GB18030 (简体中文)' },
  { value: 'big5', label: 'Big5 (繁體中文)' },
  { value: 'shift_jis', label: 'Shift_JIS (日本語)' },
  { value: 'euc-jp', label: 'EUC-JP (日本語)' },
  { value: 'euc-kr', label: 'EUC-KR (한국어)' },
  { value: 'iso-8859-1', label: 'ISO-8859-1 (Latin-1)' },
  { value: 'windows-1252', label: 'Windows-1252 (Latin-1)' },
] as const;
