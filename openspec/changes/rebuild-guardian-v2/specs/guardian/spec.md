## ADDED Requirements
### Requirement: Single owner
The daemon SHALL serialize checks, support cancellation and expose redacted events to local clients.
#### Scenario: Concurrent commands
- **WHEN** two clients request a check
- **THEN** at most one network cycle runs at a time
