# Nice to have

Ideas for later. They are not part of a slice until they move into [the design](design.md).

- [ ] **Automatic deployment to the Pi.** When a merge to `main` passes CI, the Pi gets the new
      version. The Pi should fetch signed builds itself, so that GitHub needs no way into the home
      network, and go back to the previous version if the new one does not start.
