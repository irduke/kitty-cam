# Nice to have

Ideas for later. They are not part of a slice until they move into [the design](design.md).

## Knowing what the cats are up to
In this order, because each step needs the one before.

- [ ] **Look for cats all day.** Today the camera rests while nobody watches. It would look at one
      or two small pictures a second and make no video, so the server stays cooler. Needs a
      heatsink, and a look at how warm the server gets.
- [ ] **"Cat spotted".** Turn what the detector sees into visits, with a start and an end, and send a
      notification when one starts: one for each visit, and quiet until the cat has been gone for a
      while. Perhaps with quiet hours, "first cat since this morning" or "no cat for 12 hours". The app
      shows when the last cat was seen.
- [ ] **The last 24 hours.** Record all day, scrub back on a timeline with the visits marked on it,
      and delete what is older. A cat that the detector misses costs a mark and not the video. Needs
      a USB SSD, because constant writing wears out an SD card: about 32 GB a day in high quality,
      6.5 GB in low. It also records people at home, so it stays on the server and can be turned
      off.
- [ ] **A day in a minute.** The visits of a day as one short video.
- [ ] **Places.** Mark the food bowl or the litter box, and hear about visits there.
- [ ] **Which cat it is.** Needs pictures of each cat, and probably a second model.
- [ ] **See at night.** Needs a camera for infrared and a lamp. Try first whether the detector finds
      cats in such pictures.
- [ ] **A stronger detector.** If the small model misses too many cats: the next larger one on the
      server, an accelerator board, or a computer with a GPU at home, which gets the video and sends
      back boxes.

## The app
- [ ] **A more useful dock.** Today it mixes what one does while watching with settings that one
      touches once. The dock would hold Live, Snapshot and History, and turn into the timeline in
      History. Data saver and notifications would move behind one settings button, with words next to
      them. Best done just before the timeline, which decides its shape.

## Reliability
- [ ] **Resiliency tests.** The slices already test a server restart, a camera that stops, and a
      failing router or domain provider. Still to add:
  - [ ] Slow, lossy and changing networks, such as moving from Wi-Fi to cellular
  - [ ] Power cut while saving, and a full or read-only SD card
  - [ ] The home address changing while someone watches
  - [ ] Days of continuous running without growing memory, on the server itself
- [ ] **Retry logic, reviewed as a whole.** Video, camera, router and domain name each retry on their
      own. Check that they behave when several fail at once, such as after a power cut.
- [ ] **Quality that fits by itself.** Each phone gets the sharp or the small video depending on its
      connection, without anybody tapping the leaf. Today the leaf is each phone's own choice, which
      it remembers. This comes after the owner has tried that.
