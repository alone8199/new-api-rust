/**
 * 品牌标识。
 *
 * 图形是三条并行斜线 —— 多路请求同时进入同一个网关。
 * 单色系靛紫渐变（#7170ff → #535ecb），不加任何第二种颜色；
 * 笔画刻意加粗、间距拉大，保证 16px 的浏览器标签页下也能数清是三根。
 *
 * 与 public/favicon.svg 同源，改动时两处要一起改。
 */
export function BrandMark({ size = 24, className }: { size?: number; className?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      width={size}
      height={size}
      className={className}
      role="img"
      aria-label="New API"
    >
      <defs>
        <linearGradient id="nac-brand-grad" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#7170ff" />
          <stop offset="1" stopColor="#535ecb" />
        </linearGradient>
      </defs>
      <rect width="32" height="32" rx="7" fill="url(#nac-brand-grad)" />
      <path
        d="M7.5 22 L15 9.5 M13 22 L20.5 9.5 M18.5 22 L26 9.5"
        fill="none"
        stroke="#fff"
        strokeWidth="3.2"
        strokeLinecap="round"
      />
    </svg>
  );
}
