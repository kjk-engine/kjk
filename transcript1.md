# It’s Over for Paid AI Mocap Subscriptions

- **Channel:** tiedtke.
- **URL:** https://www.youtube.com/watch?v=Ca8jQZYUi7s
- **Duration:** 7:46
- **Source Repo:** https://github.com/toyxyz/toyxyz_RGBMocap

---

### [00:00] Intro
This is the best video AI motion capture I have ever seen. And honestly, I think I might be upsetting some companies that I worked with before now that I'm showing you this. But it's so crazy good that I have to show it. This is literally the way forward, and it runs locally on your own computer.

It's called RGB MoCap, made by toyxyz. You give it a normal video, and you get a 3D animation back. Honestly, it looks so good that I'm in fact thinking of selling my Rokoko Smartsuit as well.

In this video, I show you how to install it, how the different modes work, and how you export a clean FBX with a Mixamo skeleton. So let's go.

### [00:43] Step 1: Install RGB MoCap
Step one: install. Everything you need is on toyxyz's page, and everything is free to download. Scroll down to "Install and run."

First, you install Git for Windows, then open a command prompt in the folder where you want it and clone the repository. Then you run `install.cmd`. This takes a little bit of time because it prepares the runtimes for ExMR, FlowHMR, and GVHMR. Just let it work for a few minutes.

When it's done, you start the app with `rgbmocap.cmd`. Keep the console open while the app is running.

### [01:26] The Easy Way
Or you can do it the easy way—which I did, actually. You just copy the GitHub link into ChatGPT or Claude and ask the AI assistant to install and download everything for you. Much easier.

### [01:44] Download the AI Models
You still need to download some of the models manually, though. The AI models you download in the Model Manager. Some of them need a registration, and some are gated on Hugging Face.

For example, the camera calibration model for multi-camera: you need to request access on Hugging Face first. It takes a few minutes or even a few hours, but when it's approved, you download the file and import it into the Model Manager. Same for the body models—you download it from the official website and import it here.

### [02:17] Step 2: Your First Capture with ExMR
Step two: your first capture. I start with ExMR. It's mostly the fastest solver, and it works really well both with a moving camera and a static camera.

Just drag and drop your video into the app. Here's me in my living room, which I filmed on my Google Pixel phone on a tripod. Click "Find person," so the app knows who to track. You can do this with multiple people.

### [02:47] Foot Lock & Reconstruct 3D
In the settings, I keep "Static camera" and "Smooth motion" on. Under motion correction, I use "Flat ground" with foot locks. This is very important, and it's what stops the feet from sliding around.

Then click "Reconstruct 3D," and it's going to work for a few minutes. This 21-second clip took about 3 minutes on my RTX 3090.

### [03:10] Results & Foot Locks
Now let's look at the results.

The orange and green circles are the foot locks. The feet stay on the ground when they should, and lift up when I step. And there's no foot sliding, which is super nice. You can trim the in and out points on the foot locks, very similarly to Rokoko Studio.

You can also rename the person and give them a color—very useful for when you have more than one people in the shot.

### [03:41] Mocap from Internet Videos
And it works with normal videos from the internet, too. Here is someone walking by a lake, and here is a dancer. It's very stable, even when the arms are moving fast.

### [03:52] Other Modes – FlowHMR
Moving on to the other modes. In the AI motion model menu, you can choose between ExMR, FlowHMR, GVHMR, MAMMA, and a few more.

FlowHMR is the best quality model. It just takes a little bit longer, but if you have the time, this is the one to use. It also tracks the fingers really well, which is quite cool.

### [04:18] Two Dancers, Multi-Person
Look at these two dancers—fast footwork, and they move around each other. Of course, it flips out a bit when they obstruct each other, but that's expected. But it still tracks both of them really well, and I'm super impressed by this.

### [04:33] The Backflip
But the one that really blew my mind is this one: a full backflip from one normal video. And if you remember, I've done this before. The body rotates completely in the air, and the results are super clean.

### [04:46] MAMMA Multi-Camera Mode
Then we have MAMMA, which stands for multi-angle camera model. I filmed myself from three different angles with three different cameras at the same time.

It's heavier on the GPU—as you can see, it's almost 10 gigabytes of video memory right now—and in theory, more angles gives you a more accurate motion. But honestly, I think I did something wrong here. Maybe my footage was too bad, but it took 30 minutes to solve, and the results looked awful. So I have to try more in a bigger room, I think.

### [05:22] Step 5: Export as FBX, BVH or Blender
Step five: the export. Click "Export," and you can choose between FBX, BVH, or a Blender project.

But here's the thing. Normally, you only get the animation—so, the keyframes on a skeleton. You don't get a skeletal mesh with it. And some programs in my workflow, like iClone and Unreal Engine, really prefer a mesh attached to the animation. So I recommend to retarget it to a Mixamo skeleton first.

### [05:56] Step 6: Retarget to Mixamo
Step six: retarget to Mixamo. So you need a character. Go to Mixamo and choose the Y Bot. Search for "T-pose," and then download it as an FBX Binary with skin. That's the mannequin we're going to use for the retarget.

### [06:14] Retarget in RGB MoCap
Back in RGB MoCap, click "Import" and choose the Mixamo FBX you just downloaded. Now you can see the Mixamo character next to the character. The app retargets the animation onto it. Just give it a moment, and now the Mixamo character moves exactly like me.

### [06:34] Export Character with Mesh
Then click "Export character," choose FBX, and make sure to "Include the character mesh" is checked. Each take is saved as a separate file.

Now you have a normal Mixamo skeleton with a mesh, and it's very easy to work with in iClone, Unreal Engine, or Blender.

### [06:54] Final Thoughts
So that's that. If you remember, I have shown video AI mocap on this channel before, and all of them cost money or tokens. But this one is free. It's really big in file size, but I highly recommend this over every other paid alternative there is.

Just wow. This is the future of video motion capture.

I hope this tutorial was helpful to you. If it was, please give it a like and maybe consider subscribing—that helps me a lot. If you have any questions about this process, let me know down in the comments, and I'll see you in the next one. Goodbye.
