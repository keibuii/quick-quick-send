// Files that run code when opened. A name is all there is to go by: the
// sender picks the MIME type, and nothing on the way can look inside.

const EXECUTABLE = new Set([
  // Windows
  ...['exe', 'msi', 'msix', 'appx', 'bat', 'cmd', 'com', 'scr', 'pif', 'cpl', 'msc'],
  ...['ps1', 'vbs', 'vbe', 'js', 'jse', 'wsf', 'wsh', 'hta', 'lnk', 'reg', 'jar'],
  // Office documents with macros
  ...['docm', 'xlsm', 'pptm'],
  // macOS and iOS
  ...['app', 'dmg', 'pkg', 'mpkg', 'command', 'terminal', 'ipa', 'mobileconfig'],
  // Android
  ...['apk', 'apks', 'xapk', 'aab'],
  // Linux
  ...['sh', 'run', 'deb', 'rpm', 'appimage', 'desktop'],
]);

/** By the last extension, the one that counts: `invoice.pdf.exe` is a program. */
export function isExecutable(name: string): boolean {
  // Windows ignores dots and spaces at the end of a name.
  const trimmed = name.replace(/[.\s]+$/, '');
  const dot = trimmed.lastIndexOf('.');
  return dot >= 0 && EXECUTABLE.has(trimmed.slice(dot + 1).toLowerCase());
}
