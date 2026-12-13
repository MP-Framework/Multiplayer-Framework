# Stream data for script authors

Do not add stream/ to client scripts or UI file lists. These files are not
part of the resource bundle. There is no script API for opening, mounting,
executing or approving downloads. Handle players with no content gracefully.

Use short ASCII names (letters, digits, underscore, hyphen), one extension:
ydr, yft, ytd, ydd, ymap, ytyp or ybn. Example: stream/vehicles/demo.yft.
No links or archives. Up to 8 components, 80 bytes each, 180 bytes relative;
1,024 files across all resources, 2 GB each, 16 GB total. Empty files are
rejected. SHA-256 checks integrity only. Never treat cached bytes as trusted.
