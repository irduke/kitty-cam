# Nice to have

Ideas for later. They are not part of a slice until they move into [the design](design.md).

- [ ] **Resiliency tests.** The slices already test a Pi restart, a camera that stops, and a failing
      router or domain provider. Still to add:
  - [ ] Slow, lossy and changing networks, such as moving from Wi-Fi to cellular
  - [ ] Power cut while saving, and a full or read-only SD card
  - [ ] The home address changing while someone watches
  - [ ] Days of continuous running without growing memory, on the Pi itself
- [ ] **Retry logic, reviewed as a whole.** Video, camera, router and domain name each retry on their
      own. Check that they behave when several fail at once, such as after a power cut.
- [ ] **Quality that fits by itself.** Each phone gets the sharp or the small video depending on its
      connection, without anybody tapping the leaf. Today the leaf is each phone's own choice, which
      it remembers. This comes after the owner has tried that.
