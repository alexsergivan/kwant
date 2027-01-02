// Otto: a small purple octopus. Each arm is a bot he sets up.
export function OttoMark({ size = 40, busy = false }: { size?: number; busy?: boolean }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" role="img" aria-label="Otto" className={busy ? 'biz-otto-busy' : undefined}>
      <defs>
        <radialGradient id="otto-g" cx="40%" cy="30%" r="75%">
          <stop offset="0" stopColor="#b8adff" />
          <stop offset="1" stopColor="#6c58e0" />
        </radialGradient>
      </defs>
      <g fill="none" stroke="#6c58e0" strokeWidth="5" strokeLinecap="round">
        <path d="M14 38c-6 4-8 10-4 14" />
        <path d="M22 42c-3 6-2 12 3 14" />
        <path d="M32 43c0 6 0 10 0 14" />
        <path d="M42 42c3 6 2 12-3 14" />
        <path d="M50 38c6 4 8 10 4 14" />
      </g>
      <ellipse cx="32" cy="28" rx="20" ry="18" fill="url(#otto-g)" />
      <circle cx="25" cy="27" r="4.2" fill="#fff" />
      <circle cx="39" cy="27" r="4.2" fill="#fff" />
      <circle cx="26" cy="28" r="2" fill="#1d1840" />
      <circle cx="40" cy="28" r="2" fill="#1d1840" />
      <path d="M28 35c2 2 6 2 8 0" stroke="#1d1840" strokeWidth="2" fill="none" strokeLinecap="round" />
      <circle cx="20" cy="33" r="2.4" fill="#ff9ec7" opacity=".6" />
      <circle cx="44" cy="33" r="2.4" fill="#ff9ec7" opacity=".6" />
    </svg>
  );
}
