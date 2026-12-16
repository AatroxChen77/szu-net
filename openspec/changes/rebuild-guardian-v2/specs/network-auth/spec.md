## MODIFIED Requirements
### Requirement: Multi-Zone Network Authentication
The system SHALL support teaching and dormitory authentication only on positively identified networks. Insecure dorm access SHALL require explicit network-specific consent.
#### Scenario: Probe loss
- **WHEN** DNS or the probe endpoint fails
- **THEN** the guardian diagnoses connectivity without submitting credentials
#### Scenario: Accepted login
- **WHEN** a portal accepts a login
- **THEN** a separate connectivity check is required before indicating online
