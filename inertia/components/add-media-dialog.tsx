import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Checkbox } from '@/components/ui/checkbox'
import { Skeleton } from '@/components/ui/skeleton'
import { Select, SelectPopup, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Spinner } from '@/components/ui/spinner'
import { useState, useEffect } from 'react'

export type MediaType = 'artist' | 'album' | 'song' | 'movie' | 'tvshow' | 'author' | 'book'

export interface QualityProfile {
  id: string
  name: string
  mediaType: string
  minSizeMb?: number | null
  maxSizeMb?: number | null
}

export interface AddMediaDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  mediaType: MediaType
  title: string
  description: string
  qualityProfiles: QualityProfile[]
  loading?: boolean
  adding?: boolean
  onAdd: (qualityProfileId: string, options?: { follow?: boolean }) => void
  // TV show specific
  episodeSelectionSummary?: React.ReactNode
  onChangeEpisodeSelection?: () => void
  // Artist / author: opt in to requesting new releases automatically
  showFollowOption?: boolean
}

const mediaTypeLabels: Record<MediaType, string> = {
  artist: 'Artist',
  album: 'Album',
  song: 'Song',
  movie: 'Movie',
  tvshow: 'TV Show',
  author: 'Author',
  book: 'Book',
}

export function AddMediaDialog({
  open,
  onOpenChange,
  mediaType,
  title,
  description,
  qualityProfiles,
  loading = false,
  adding = false,
  onAdd,
  episodeSelectionSummary,
  onChangeEpisodeSelection,
  showFollowOption = false,
}: AddMediaDialogProps) {
  const [selectedQualityProfile, setSelectedQualityProfile] = useState<string>('')
  const [follow, setFollow] = useState(false)

  // Set default profile when dialog opens
  useEffect(() => {
    if (open && qualityProfiles.length > 0) {
      setSelectedQualityProfile(qualityProfiles[0].id)
    }
  }, [open, qualityProfiles])

  const handleAdd = () => {
    if (!selectedQualityProfile) return
    onAdd(selectedQualityProfile, { follow })
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            {mediaType === 'song' ? 'Download' : 'Add'} {title}
          </DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        {loading ? (
          <div className="space-y-4 py-4" aria-busy="true">
            <div className="space-y-2">
              <Skeleton className="h-4 w-28" />
              <Skeleton className="h-9 w-full" />
            </div>
          </div>
        ) : (
          <div className="space-y-4 py-4">
            <div className="space-y-2">
              <Label>Quality Profile</Label>
              <Select value={selectedQualityProfile} onValueChange={setSelectedQualityProfile}>
                <SelectTrigger>
                  <SelectValue placeholder="Select profile">
                    {(value: string) =>
                      qualityProfiles.find((p) => p.id === value)?.name || 'Select profile'
                    }
                  </SelectValue>
                </SelectTrigger>
                <SelectPopup>
                  {qualityProfiles.map((p) => (
                    <SelectItem key={p.id} value={p.id}>
                      {p.name}
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
            </div>
            {episodeSelectionSummary && (
              <div className="text-sm text-muted-foreground border border-border rounded-xl p-3 bg-muted/50">
                {episodeSelectionSummary}
                {onChangeEpisodeSelection && (
                  <Button
                    variant="link"
                    size="sm"
                    className="ml-2 h-auto p-0 text-sm"
                    onClick={onChangeEpisodeSelection}
                  >
                    Change
                  </Button>
                )}
              </div>
            )}
            {showFollowOption && (
              <div className="flex items-start gap-2">
                <Checkbox
                  id="follow"
                  checked={follow}
                  onCheckedChange={(c) => setFollow(c as boolean)}
                  className="mt-0.5"
                />
                <div className="space-y-0.5">
                  <Label htmlFor="follow" className="font-normal cursor-pointer">
                    Follow new releases
                  </Label>
                  <p className="text-xs text-muted-foreground">
                    Requests new {mediaType === 'author' ? 'books' : 'albums'} as they come out.
                    Nothing already released is requested — pick those yourself.
                  </p>
                </div>
              </div>
            )}
          </div>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button onClick={handleAdd} disabled={adding || !selectedQualityProfile}>
            {adding && <Spinner className="size-4" />}
            {mediaType === 'song' ? 'Download song' : `Add ${mediaTypeLabels[mediaType]}`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
