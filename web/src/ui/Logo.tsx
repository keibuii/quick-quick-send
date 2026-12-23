/** The room as a Q with its five receivers; the same drawing as public/icon.svg. */
export function Logo() {
  return (
    <svg className="logo" viewBox="72 64 368 368" aria-hidden>
      <circle className="logo-room" cx="256" cy="262" r="62" strokeWidth="36" />
      <path className="logo-room" d="M279.5 294.4L338.3 375.3" strokeWidth="34" />
      <circle cx="256" cy="110" r="38" />
      <circle cx="400.6" cy="215" r="38" />
      <circle cx="345.3" cy="385" r="38" />
      <circle cx="166.7" cy="385" r="38" />
      <circle cx="111.4" cy="215" r="38" />
    </svg>
  );
}

/** The name in the logo's two colours; the same in every language. */
export function AppName() {
  return (
    <>
      QuickQuick<span className="app-name-send">Send</span>
    </>
  );
}
