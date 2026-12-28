export function clock(value: number) {
  const whole = Math.floor(value)
  const hours = Math.floor(whole / 3600)
  const pad = (n: number) => String(n).padStart(2, '0')
  return (hours ? hours + ':' : '') + pad(Math.floor(whole / 60) % 60) + ':' + pad(whole % 60)
}
