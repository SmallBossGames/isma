# UC-008: Configure and Load/Store Simulation Parameters

## Description

This use case describes setting up simulation parameters in the right-side settings panel and persisting them as preset files for later reuse. This allows users to save complex parameter configurations and reload them for different simulation runs.

## Actors

- **User** — configures simulation parameters, saves and loads presets

## Precondition

- Application is running (UC-001 completed)
- The right-side settings panel is visible

## Main Flow

### Part A: Configuring Parameters

1. **User adjusts parameters** in the right-side settings panel:
   a. **Time range** (Cauchy Initials):
      - Start time — when the simulation begins (default: 0.0)
      - End time — when the simulation ends (default: 10.0)
      - Initial step — the starting step size for integration (default: 0.1)
   b. **Integration method:**
      - Method — selected from the server's available algorithms (e.g., Euler, Runge-Kutta variants)
      - Accurate — enables adaptive step-size control (adjusts step size dynamically to maintain precision)
      - Accuracy — the tolerance for adaptive integration (only editable when "Accurate" is checked, default: 0.1)
      - Stable — enables stability control to prevent numerical divergence
   c. **Event detection** (zero-crossing detection):
      - In use — enables detection of when variables cross zero (default: unchecked)
      - Gamma — sensitivity threshold for event detection (only editable when "In use" is checked, default: 0.8)
      - Low border — minimum step size during event detection (only editable when "In use" is checked, default: 0.001)

2. **Parameters are applied immediately** to the settings panel — changes are reflected as the user adjusts them.
3. **Parameters are not sent to the server** until the user clicks "Run". At that point, the current values are captured and used for the simulation.

### Part B: Storing Parameters

4. **User triggers store settings** — via toolbar button or Simulation → Store Settings menu.
5. **A file chooser dialog opens** filtered for parameter files (`.params.json`).
6. **User selects a location and filename.**
7. **Current parameters are saved** to the file, including:
   - Time range (start, end, step)
   - Integration method settings (method, accuracy, stability)
   - Event detection settings (enabled/disabled, gamma, low border)

### Part C: Loading Parameters

8. **User triggers load settings** — via toolbar button or Simulation → Load Settings menu.
9. **A file chooser dialog opens** filtered for parameter files (`.params.json`).
10. **User selects a previously saved parameter file.**
11. **The settings panel is updated** with the loaded values:
    - Time range fields show the saved start, end, and step
    - Integration method dropdown shows the saved method
    - Checkboxes reflect the saved boolean settings
    - Event detection fields show the saved values

## Alternative Flows

### A1: No integration methods available

At step 1b, if the server was unavailable at startup and no methods were loaded, the integration method dropdown is empty. The user must restart the application after the server becomes available.

### A2: Conditional field availability

At step 1, several fields are conditionally enabled:
- Accuracy field is disabled when "Accurate" is unchecked
- Gamma field is disabled when "In use" is unchecked
- Low border field is disabled when "In use" is unchecked

Disabled fields cannot be edited. The runner ignores the corresponding options unless the controlling checkbox is set.

### A3: Corrupted parameter file

At step 10, if the parameter file is malformed or contains unrecognized data, the load operation fails silently. No error message is shown to the user.

## Postcondition

- Parameters are either saved to a preset file or loaded from one
- The settings panel reflects the current (saved or loaded) values
- The next simulation run will use the current parameter values

## Related Use Cases

- **UC-006** — Running a simulation (uses the configured parameters)
- **UC-001** — Application startup (integration methods loaded from server)
