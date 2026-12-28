/** Original streams the file untouched. Compatible converts it on the server. */
export function PlayerQuality({
  compatible,
  change,
}: {
  compatible: boolean
  change: (compatible: boolean) => void
}) {
  return (
    <label
      className="player-select quality"
      title={
        compatible
          ? 'Compatible converts the file on the server so this browser can play it'
          : 'Original plays the file as it is'
      }
    >
      <span aria-hidden="true">
        <span className="quality-prefix">Quality: </span>
        {compatible ? 'Compatible' : 'Original'}
      </span>
      <select
        aria-label="Quality"
        value={compatible ? 'compatible' : 'original'}
        onChange={(event) => change(event.target.value === 'compatible')}
      >
        <option value="original">Original</option>
        <option value="compatible">Compatible</option>
      </select>
    </label>
  )
}
