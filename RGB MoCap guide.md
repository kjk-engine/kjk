# RGB MoCap — Combined Guide & Tips

- **Repo:** https://github.com/toyxyz/toyxyz_RGBMocap
- **Sources:** Combined from `transcript1.md` (tiedtke.) and `transcript2.md` (PixelicaCG)
- **Requirements:** Free, runs 100% locally on your GPU (no suit, markers, or subscriptions), but uses **a lot of disk space** for models and runtimes.

---

## 1. Installation

### Option A — Manual (Git)
1. Install **Git for Windows**.
2. Open Command Prompt in your target folder and clone the repository.
3. Run `install.cmd` (takes a few minutes; sets up runtimes for ExMR, FlowHMR, and GVHMR).

### Option B — Manual (ZIP)
1. Click the arrow beside **Code** on GitHub → **Download ZIP** and extract it.
2. Double-click `install.cmd` to run the installer, then close the CMD window.

### Option C — AI Agent
- Paste the GitHub link into ChatGPT or Claude (or use the repo's agent install instructions) and ask it to install and download everything.

### Launching
- Run `rgbmocap.cmd`.
- **Keep the console window open** while the app is running.

---

## 2. Downloading Models (Model Manager)

Open the **Model Manager** after launching. Download models in this fallback order:
1. Click **Download All**.
2. If that errors, use **Auto Download** one by one.
3. If that still fails, use **Manual Download**: click the download link, save the file, then click **Import** and select it.

### Gated / Manual Models
- Some models require registration or Hugging Face access approval (e.g., the **multi-camera calibration model**—request access on Hugging Face, wait minutes to hours for approval, then download and import).
- Body models also need to be downloaded from their official site and imported into the Model Manager.

---

## 3. Choosing a Motion Capture Model

| Model | Best For | Pros | Caveats |
| :--- | :--- | :--- | :--- |
| **ExMR** *(also called XMR)* | Default / all-rounder | Fastest solver; good speed-to-quality balance; works with **static and moving cameras**; captures fingers; stable on fast arm motion | Hand depth accuracy is weaker than FlowHMR |
| **FlowHMR** | Best overall quality | Most natural, human-like motion; tracks fingers well; handles **multi-person** shots (e.g., two dancers) | Slower than ExMR; brief glitches when subjects occlude each other |
| **GVHMR** | Extreme / acrobatic motion | Handles unusual movements well (e.g., full backflips with complete airborne rotation) | Less consistent overall; **interpolates across video cuts**, causing glitchy/flying motion |
| **MAMMA** | Multi-camera (3+ angles) | In theory, more accurate from multiple synced angles | Very heavy (**~10 GB VRAM**); in tiedtke.'s test it took 30 min and produced poor results in a small room |

---

## 4. Capturing Motion from Video

### Input Tips
- Use `File → Open Video` or drag and drop a clip (phone on a tripod, webcam, or clean full-body internet clips work).
- For cutscenes/custom animations, filming yourself usually beats stock clips.
- Avoid **hard cuts** in the clip (especially with GVHMR) and overly chaotic/ambiguous footage.

### Step-by-Step
1. Click **Find Person** to detect who to track (supports multiple people).
   - You can rename each person and assign a color to tell them apart in multi-person shots.
2. Configure settings:
   - **Static camera:** ON (if filmed on a tripod/stationary camera).
   - **Smooth motion:** ON.
   - **Motion correction:** Use **Flat ground** with **Foot locks** ON—this is the key setting to stop foot sliding.
   - **Finger refinement:** ON if you want cleaner finger capture (used with FlowHMR).
   - **Track face:** ON only if you need facial motion.
   - **Resource mode:** Switch to **Low memory** if VRAM/RAM is tight.
3. Click **Reconstruct 3D** *(no need to click Analyze 2D first)*.
   - **Speed reference:** A 21-second clip took ~3 minutes with ExMR on an RTX 3090.

### Reviewing & Cleaning Up Foot Locks
- Orange and green circles indicate active **foot locks**.
- You can trim the **in and out points** of foot locks to clean up planted feet (similar to Rokoko Studio).

---

## 5. Retargeting to Mixamo & Exporting

### Why Retarget First
- Direct export (`FBX`, `BVH`, or Blender project) gives you **keyframes on a skeleton only—no skeletal mesh**.
- Programs like **iClone** and **Unreal Engine** generally prefer a mesh attached to the animation.

### Getting a Clean Mixamo Character
- **For a standard mannequin (tiedtke.):** Go to Mixamo → pick **Y Bot** → search **T-pose** → download as **FBX Binary with skin**.
- **For a custom character (PixelicaCG):** Upload your custom character mesh to Mixamo and auto-rig it there (importing rigs made elsewhere threw errors in RGB MoCap). Download as FBX.
  - **Pose conflict to watch:** tiedtke. recommends downloading **T-pose**; PixelicaCG recommends **Original Pose** (not T-pose) for retargeting. Either way, **match your export rest-pose setting** to whichever pose you downloaded.

### Retargeting Inside RGB MoCap
1. Go to `File → Import Character` and select the Mixamo FBX.
2. Select the imported character in the left panel and click **Retarget**.
3. Hide the source/main model in the viewport so the two rigs don't overlap.

### Exporting
- Click **Export character** (or Export) and pick **FBX**, **BVH**, or **Blender (`.blend`)**.
- Check **Include the character mesh** if you want a skeletal mesh attached.
- Choose export scope (all captures or a single take—each take saves as a separate file).
- Match the **rest pose** option to the Mixamo pose you used.
- Leave **Export Face** OFF if you didn't track facial motion.

---

## 6. Retargeting in Blender (Bulletproof Retarget)

For fast two-click retargeting onto another rig in Blender:
1. Install the free **Bulletproof Retarget** add-on: https://extensions.blender.org/add-ons/bulletproof-retarget/ (`Edit → Preferences → Add-ons` → install ZIP).
2. Import the skeleton FBX exported from RGB MoCap.
3. Press `N` to open the N-panel → **Bulletproof Retarget**.
4. Set **Source** = RGB MoCap skeleton, **Target** = your character rig.
5. Click **Retarget Animation**.

---

## 7. Housekeeping
- Use `File → Open Project Folder` to back up files or **delete old projects** to free up disk space.
