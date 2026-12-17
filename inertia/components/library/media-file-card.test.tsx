import { render, screen } from '@testing-library/react'
import { FileFacts, MediaFileCard } from './media-file-card'

describe('FileFacts', () => {
  it('renders the episode details supplied by the file summary', () => {
    render(<FileFacts facts={['WEB-DL', 'h264', 'EAC3 5.1']} />)
    expect(screen.getByText('WEB-DL')).toBeInTheDocument()
    expect(screen.getByText('h264')).toBeInTheDocument()
    expect(screen.getByText('EAC3 5.1')).toBeInTheDocument()
  })
})

describe('MediaFileCard', () => {
  const specs = [
    { label: 'Video', value: '1920 × 820 h264' },
    { label: 'Size', value: '1.2 GB', mono: true },
    { label: 'Audio', value: null },
  ]

  it('shows the file name and keeps the full path on its tooltip', () => {
    render(<MediaFileCard path="/media/movies/Arrival (2016)/Arrival.mkv" specs={specs} />)

    const name = screen.getByText('Arrival.mkv')
    expect(name).toHaveAttribute('title', '/media/movies/Arrival (2016)/Arrival.mkv')
    expect(screen.queryByText('/media/movies/Arrival (2016)/Arrival.mkv')).not.toBeInTheDocument()
  })

  it('labels the measurements and skips the ones the probe did not answer', () => {
    render(<MediaFileCard path="/media/movies/Arrival.mkv" specs={specs} />)

    expect(screen.getByText('Video')).toBeInTheDocument()
    expect(screen.getByText('1920 × 820 h264')).toBeInTheDocument()
    expect(screen.queryByText('Audio')).not.toBeInTheDocument()
  })
})
