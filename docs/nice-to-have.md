# Nice to have

Ideas for later. They are not part of a slice until they move into [the design](design.md).

- [ ] **Automatic software updates.** When a merge to `main` passes CI, the Pi gets the new
      version. The Pi should fetch signed builds itself, so that GitHub needs no way into the home
      network, and go back to the previous version if the new one does not start. This includes
      security updates for Raspberry Pi OS.
- [ ] **Resiliency tests.** The slices already test a Pi restart, a camera that stops, and a failing
      router or domain provider. Still to add:
  - [ ] Slow, lossy and changing networks, such as moving from Wi-Fi to cellular
  - [ ] Power cut while saving, and a full or read-only SD card
  - [ ] The home address changing while someone watches
  - [ ] Days of continuous running without growing memory, on the Pi itself
- [ ] **Retry logic, reviewed as a whole.** Video, camera, router and domain name each retry on their
      own. Check that they behave when several fail at once, such as after a power cut.
