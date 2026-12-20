# Paid AI Mocap Is Officially Dead !!

- **Channel:** PixelicaCG
- **URL:** https://www.youtube.com/watch?v=cxOlXXPjgYk
- **Duration:** 8:07
- **Source Repo:** https://github.com/toyxyz/toyxyz_RGBMocap
- **Addon Mentioned:** Bulletproof Retarget (`https://extensions.blender.org/add-ons/bulletproof-retarget/`)

---

### [00:00] Intro & Demo
Hey, take a look at this.

Not bad, right? But here's the cool part: none of these were handmade. All the movement came from this video. And the best part, you don't need no fancy shit—no suit, no studio, no AI mocap plan. All you need is your phone and this nice tool.

Sounds amazing, right? So in this video, I'm going to show you how you can turn your own video, or any video you can find on the internet, into animation really fast. So let's see how far we can take this.

### [00:31] Downloading & Installing RGBMocap
First, hit the link in the description. There's a manual and agent way to install, and both are super easy. Since my brain and hands are working for now, I'm going to show you the manual way.

For that, just click on the arrow besides the Code button and click on "Download ZIP." After downloading and extracting the zip file, we got the RGBMocap folder. In the folder, double-click on `install.cmd` and run the installer, and click on this one. It will download some files from Jensen Huang's girlfriend, and then you're good to go.

Press anything to close the CMD window. Now run the `rgbmocap.cmd` file and click on "Run."

### [01:08] Setting Up Models in Model Manager
First thing first, after launching the tool, you gotta hit the Model Manager and download two, three dozen petabytes of open-source models. So for that, just click on "Download All," or if you get any errors, just click on "Auto Download" one by one.

And if that also didn't work, then you're [f***ed] up and you gotta click on "Manual Download." But thank God, it's just two clicks. All you need to do is to click the download button and download the model from the link, then easily click on "Import" and select the downloaded model. Easy as that.

### [01:48] Comparing GVHMR, FlowHMR & XMR
Cool. Now that we've downloaded approximately every single file on the internet, let's quickly go through the first three motion capture models specially trained for single-person use cases that RGBMocap offers.

First up: **GVHMR**. It is not the most consistent one, but it has a weird talent for capturing unusual movements—backflip and all kinds of chaotic acrobatics. Basically, if sitting still isn't your thing, GVHMR might be your guy.

**FlowHMR**. This one's the perfectionist of the family. It's a bit slower, but tends to deliver the best overall motion quality. If you want your character to move like an actual human instead of someone controlled by a shopping cart, FlowHMR is a solid choice.

Next, we have **XMR**. This is the default model and a great all-rounder. It offers a good balance between processing speed and motion quality, and it captures finger movement too.

### [02:38] Capturing Motion from Video (FlowHMR)
Now it's time for the fun part. Just click on File → Open Video and pick any video that has a person on it. You can basically pick any silly full-body clip from the internet. You can find all sorts of poses and even dances on Pinterest and even TikTok. It will support basically everything, but don't feed it really weird stuff like this one, 'cause it gets confused and won't work.

But if you want to make a cool cutscene or a short animation, the best approach is to take your phone and film yourself actually doing the movement you want, like me. Don't be shy—it will work great, as I'm going to show you now.

Okay, find your file, then click on "Find Person." Also, you can change the color of the detection box for—I don't know why, but you can.

Also, I'm using FlowHMR for the first test. So let's turn on "Finger refinement" for better finger capture, and "Track face" for—I don't know, tracking face. Oh, and also, if RAM Altman ate all of your RAMs, fear not: in the resource mode, click on "Low memory" to work with your 512 MB cute computer. And in the end, click on "Reconstruct 3D" to finalize the capture operation.

I don't know why, but this thing turned me into Shrek for some reason. Anyway, it did a pretty solid job, so let's test the next one.

### [03:51] Testing GVHMR & XMR
Let's see the G-v-h-m-r with the same exact settings as the previous one. Once again, let's click on "Find Person" and change the color to something un-Shreky as possible. And click on "Analyze 2D"—although it wasn't necessary—and after that, click on "Reconstruct 3D."

God damn it. Now it looks like Garfield with DLSS 5 on. Great. And what the hell is this movement? Why am I flying? Well, it looks like it did a good job, but when the footage cuts, it tried to reproduce the frames between it and made me fly. That's why. But yeah, overall, it's pretty solid.

And lastly, let's try XMR. Well, if you don't mind the movement and accuracy of the hand depth, we can say it did a good job—especially with the hand motion.

So now we can choose which one to continue. And I think we can all agree that FlowHMR was the best one for this situation.

### [04:44] Rigging Your Character with Mixamo
So let's change the Shrek model for our banger mannequin model. For that, first we need to export the model to FBX format.

Now in Mixamo, we can use all of our characters available or use our own character. For that, simply upload the character and rig it using Mixamo Rig. I noticed when I import the characters from anywhere else, I got an error, but with this method, it works amazing. Now just download the model FBX—but for retargeting, make sure to set the pose to **Original Pose**, not T-pose. Don't be me.

### [05:19] Retargeting & Exporting from RGBMocap
Cool. Now head back to RGBMocap, and in the File menu, click on "Import Character" and select the character you just rigged. Then in the left menu, click on your character you just imported and click "Retarget." Done. Now you can hide the main model so you don't see a monster with four hands and legs... and two heads.

Oh, and before I forget, there's one more thing. In the File menu, you can open your project folder to backup your files, delete old projects, or even send your precious motion data straight into your Chinese AI overlords so they can train their army of killer robots... I mean, garden robots.

And for the final step, let's export our motion so we can use it in any 3D software and game engines. There's plenty of options, such as export scope to export all the captures or just one take, and formats such as FBX, `.blend` file, and also rest pose—make sure to match it with the Mixamo pose earlier. Also there's an "Export Face" option if you used facial motion, but since I didn't, I'm going to leave it off.

### [06:25] Retargeting in Blender (Bulletproof Retarget)
After exporting, we need to retarget the rig to the character. For that, I found this free add-on called **Bulletproof Retarget** that can retarget with only two clicks. Banger tool, for real.

So just download the zip file, go to Edit → Preferences → Add-ons, then install it like every other add-on. Now import the skeleton we downloaded from RGBMocap. Then press `N` to open the N-panel, and in the Bulletproof Retarget menu, select the skeleton as source and select the character as target, then hit the "Retarget Animation" button. Easy as that.

Now we got the real footage to 3D animation in less than five minutes. What a world we live in, huh? Thanks for watching!

### [07:05] My Gumroad Tools (Hair Card Studio & EyeForge 2.0)
Also, you can check out my Gumroad to download lots of other stuff, like **Hair Card Studio**, where you can make customized game-ready hair cards in only a few seconds. It basically has everything, from spread to thickness and height, or effects like curl and frizzy hair. And at the end, you'll have a rendered hair card ready to be used.

Or you can get **EyeForge**, which I recently updated to version 2.0. With this tool, you can easily make your customized eyes with only a few clicks—switch between stylized, realistic, anime, change the eye color, pupil shape, and a lot of other things. It has all the baking and export features with different poly counts so you can use it for any purpose you want.

There's also a lot of real-time tutorials and process videos on my Gumroad. All of the links are down in the description. Check them out if you're interested.

See you on the next one. Peace!
