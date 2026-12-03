interface BrandMarkProps {
  size?: number;
  className?: string;
}

export function BrandMark({ size = 24, className }: BrandMarkProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 40 40"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={className}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="gs-mark-bg" x1="0" y1="0" x2="40" y2="40" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#A99BFF" />
          <stop offset="0.5" stopColor="#6A57FF" />
          <stop offset="1" stopColor="#4A36F0" />
        </linearGradient>
      </defs>
      <rect width="40" height="40" rx="9.6" fill="url(#gs-mark-bg)" />
      <rect x="7" y="13.4" width="12" height="13.2" rx="3.2" fill="#FFFFFF" fillOpacity="0.22" />
      <rect x="11" y="12.2" width="13.8" height="15.6" rx="3.6" fill="#FFFFFF" fillOpacity="0.45" />
      <rect x="16.2" y="10.8" width="16.8" height="18.4" rx="4.2" fill="#FFFFFF" />
      <path d="M22.6 16.6 L27.8 20 L22.6 23.4 Z" fill="#5A47FA" stroke="#5A47FA" strokeWidth="1.4" strokeLinejoin="round" />
    </svg>
  );
}
