## MODIFIED Requirements
### Requirement: Modern GUI Dashboard
The desktop SHALL use a Tauri client displaying actual daemon state and storing credentials through the daemon.
#### Scenario: First run
- **WHEN** credentials are missing
- **THEN** display setup even when start hidden is selected
#### Scenario: Closing a window
- **WHEN** the window is dismissed
- **THEN** background monitoring remains available independently of the window
