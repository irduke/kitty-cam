# Nice to have

Ideas for later. They are not part of a slice until they move into [the design](design.md).

- [ ] **Signed updates.** Merges to `main` reach the Pi by themselves (see
      [Working on it from afar](remote-work.md)), and the Pi trusts whatever GitHub hands it.
      Signing builds with a key that GitHub does not have would remove that trust.
- [ ] **Resiliency tests.** The slices already test a Pi restart, a camera that stops, and a failing
      router or domain provider. Still to add:
  - [ ] Slow, lossy and changing networks, such as moving from Wi-Fi to cellular
  - [ ] Power cut while saving, and a full or read-only SD card
  - [ ] The home address changing while someone watches
  - [ ] Days of continuous running without growing memory, on the Pi itself
- [ ] **Retry logic, reviewed as a whole.** Video, camera, router and domain name each retry on their
      own. Check that they behave when several fail at once, such as after a power cut.
