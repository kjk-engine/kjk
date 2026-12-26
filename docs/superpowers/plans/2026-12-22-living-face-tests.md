# Tests for the living face

This file holds the tests for the goal "Bastila's living face". A test counts as passed only when its measured value has been shown. Nobody may loosen a limit to make a test pass.

## Who does what

- Opus 5.6 leads. It plans, writes the code, checks what comes back and makes every decision.
- Gemini Neon agents do the research. They find studies, reference videos and pictures, cut out frames and take first measurements. They work in parallel and are used often.
- Each finding comes with a link to its source. Opus opens the source before it relies on a number.
- Other Gemini Neon agents act as judges. A judge has not worked on the face, and is not told which film is new, old or real.

## 1. References

No work on the expressions or the speech starts before this part is done.

1. Each of the 14 expressions has at least 6 film clips of real people, 3 women and 3 men. Each clip shows the expression begin, stay and end.
2. Speech has at least 24 clips with clear sound and a face seen from the front. They come from at least 6 speakers, and cover calm, angry, afraid, sad and happy speech.
3. Good places to start are RAVDESS (24 actors who all say the same two sentences) and MEAD (60 actors, 8 emotions, 3 strengths). They do not cover the shy smile, the smirk, the polite smile or pain, so these need other sources.
4. The licence of every source is written down. RAVDESS may not be used commercially without a separate licence. The licence of MEAD was not found and has to be checked. All clips stay on this PC, outside the repository.
5. The same face tracker measures the real clips and our own films. It measures the brows, lids, cheeks, nostrils, lips, jaw, chin, head and eyes in every frame.
6. Only movement is compared. Each person's resting face is subtracted, and the result is divided by the distance between the eyes. Bastila therefore keeps her own face, and nobody's likeness is copied.

### The tests are tested first

7. Real clips that were left out of the reference must pass the tests in parts 2, 3 and 4.
8. Films with a deliberate fault must fail. The faults are a smile that moves only the mouth, speech that is 150 ms late, a mouth that never closes on M, and head movement taken from another line.
9. A judge's answers count only if that judge finds at least 90% of these faulty films.

## 2. Expressions

The muscles below are the starting point. AU means "action unit", the standard number for one muscle movement of the face. Studies agree that real people vary, so the clips from part 1 decide where they differ from this table.

| Expression | Muscles that must move | What must not happen |
|---|---|---|
| Smile | Lip corners up (AU12), light cheek raise (AU6) | Open lips |
| Polite | Lip corners up (AU12) | Cheek raise |
| Shy | Lip corners up (AU12), pressed lips (AU24), eyes down | Visible teeth |
| Smirk | One lip corner up (AU12 on one side) | Equal sides |
| Happy | AU6, AU12, lips part (AU25) | Visible lower teeth |
| Grin | The same as happy, but stronger, with narrow eyes (AU7) | Visible lower teeth |
| Laughing | AU6, AU12, AU25, open jaw (AU26) | A still face or a still head |
| Sad | Inner brows up (AU1), brows together (AU4), lip corners down (AU15) | Cheeks as in a smile |
| Angry | Brows down (AU4), tight lids (AU7), and usually wide upper lids (AU5) and tight lips (AU23) | Raised inner brows |
| Afraid | Brows up and together (AU1, AU2, AU4), wide eyes (AU5), stretched lips (AU20) | Raised lip corners |
| Surprised | Brows up (AU1, AU2), wide eyes (AU5), dropped jaw (AU26) | Brows pulled together |
| Disgusted | Wrinkled nose (AU9) or raised upper lip (AU10) | Wide eyes |
| Contempt | One lip corner tightened (AU14 on one side) | Equal sides |
| Pain | Brows down (AU4), AU6 or AU7, AU9 or AU10, closing eyes (AU43) | Wide eyes |

1. Every muscle in the second column moves, and nothing in the third column happens.
2. At least 90% of the measured movements at the strongest moment lie inside the range that the real people show. No movement lies more than 25% outside it.
3. The time to rise, the time to fall and the order in which the parts move lie inside the range of the real clips. Published studies give 0.5 to 0.75 seconds for the rise of a spontaneous smile.
4. At least 5 judges see silent films of our expressions and of the real clips, in random order and without names. They recognise our expressions at least as often as the real ones. All seven smiles count as "smile" in this test, and tests 1 to 3 tell them apart. People themselves recognise only about 58% of acted emotions from the face alone, so the real clips set the limit and not 100%.

## 3. Lips and speech

The original lip files are a likely cause of the mechanical look. The 18,206 lip files of KOTOR 1 name on average 7.7 mouth shapes per second. Each is one of 16 fixed shapes, and the file does not say how strong it is. The timing and the strength of the sounds should therefore come from the voice recording itself. The lip file is only the fallback.

1. **Closed lips.** The lips touch on every B, M and P. The lower lip meets the upper teeth on every F and V. This holds for 100% of these sounds in all test lines, measured on the mesh.
2. **Timing.** The middle of each closure is within 40 ms of the sound in at least 95% of cases, and never more than 80 ms away. The sounds are marked by a speech aligner and corrected by hand. Viewers notice sound that comes 45 ms too early or 125 ms too late.
3. **Neighbouring sounds.** The mouth prepares for the next sound. The lips are already round during the S of "sue", and are not round during the S of "see". Ten such word pairs show the difference.
4. **Natural movement.** The speed and the size of the lip and jaw movements lie inside the range of the real clips. The jaw, the upper lip and the lower lip do not all move in step. The mouth opens and closes mostly 2 to 7 times per second, as in real speech. No shape is frozen between two sounds.
5. **Against a real actor.** The engine gets only the sound of 20 real clips that were not used for tuning. Its mouth opening, mouth width and jaw are compared with the filmed actor. The engine must come at least as close to the actor as another actor who says the same sentence. The mean timing error is at most 50 ms. The best research systems in a 2025 comparison reached 49 to 62 ms.
6. **Lip reading.** Judges see silent films and choose the right sentence out of four. They succeed with our films at least as often as with the real ones.

## 4. Acted voice lines

1. There are 6 Bastila lines of 5 to 15 seconds. The tones are calm, angry, afraid, sad, dry humour and warm. There are also 2 lines of a male KOTOR character.
2. Each line has a script for the performance in a small data file. The script says word by word what the head, eyes, brows, lids, blinks, breathing and expression do. It also names the tone of each part of the line. Agents can later write the same files for all other lines.
3. The feeling changes within the line, at the word where the voice changes. The face reacts slightly before the word and does not drop to neutral at the end.
4. The head movement lies inside the range of real clips with the same tone. In a published recording of one actress, the head moved on its most active axis by 9.5 degrees on average in neutral speech, 13.7 in sad, 17.7 in happy and 16.1 in angry speech.
5. The head follows the voice. The canonical correlation between the head movement and the pitch and loudness is at least 0.6. The same recording gave 0.69 to 0.74.
6. She blinks about as often as people in conversation, which is about 26 times per minute. The engine now blinks 14 times per minute. Most blinks fall in pauses, at the ends of phrases or with a large eye movement. The eyes start a turn before the head does.
7. **Compared with motion capture.** Four real clips are used. One film shows the actor's tracked movement on Bastila's face. The other shows our own performance on the same face, with the same sound, light and camera. Judges say which one came from a real person. They are right in at most 60% of at least 80 answers. Pure guessing gives 50%.
8. **Compared with today.** Judges prefer the new version of each of the 8 lines to the version from the start of this goal in at least 90% of the answers.

## 5. Other faces

1. There are 6 named faces, 3 women and 3 men. They differ in age, skin colour, width of the face, fullness of the lips and shape of the eyes.
2. All 6 pass tests 2.1, 2.2, 2.4, 3.1 and 3.2 with all 14 expressions and 2 voice lines each.
3. `check_emotions.py female male --count 200`, `check_smile.py`, `check_faces.py` and `check_mouth.py --shapes` pass. No triangle turns over, no tooth or gum comes through a lip, and no eyelids cross.
4. The faces stay different from each other while they smile and speak.

## 6. Bastila's face in close-up

1. At rest her face stays within 0.5 mm of the shape that the owner approved.
2. Photos in three light setups show her whole face, eyes, mouth and skin beside the owner's reference picture.
3. There are no dark spots above the teeth, no dark lines between the teeth and no grey gum shadow.
4. Three judges list every fault that they see in the photos and films. Each fault is fixed, or is shown to the owner with a reason.

## 7. When a test does not pass

After five clearly different attempts at the same test, the agent asks Gemini Astra for advice and tries once more. If the test still fails, the agent shows the best result, the measured value and the reason, and goes on with the next test. The final report lists it as failed.

## Sources

- Timing that viewers notice: [ITU-R BT.1359](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1359-1-199811-I!!PDF-E.pdf)
- Timing error of research systems: [Perceptually Accurate 3D Talking Head Generation, 2025](https://arxiv.org/abs/2503.20308)
- Speed of mouth movement: [The Natural Statistics of Audiovisual Speech, 2009](https://pmc.ncbi.nlm.nih.gov/articles/PMC2700967/)
- Head movement for each emotion: [Rigid Head Motion in Expressive Speech Animation, 2007](https://graphics.cs.uh.edu/wp-content/uploads/papers/2007/T-ASL-Headmotion_0703.pdf), Table I
- Blinks per minute: [Analysis of blink rate patterns in normal subjects, 1997](https://pubmed.ncbi.nlm.nih.gov/9399231/)
- Rise of a smile: [Schmidt and others](https://pmc.ncbi.nlm.nih.gov/articles/PMC2843933)
- How often people recognise acted emotions: [CREMA-D](https://pmc.ncbi.nlm.nih.gov/articles/PMC4313618)
- Muscles in a face in pain: [study that uses the Prkachin and Solomon scale](https://pmc.ncbi.nlm.nih.gov/articles/PMC3296481)
- Variation in the muscles of anger and other emotions: [comparison of models, 2022](https://pure.uva.nl/ws/files/116157944/sciadv.abq8421.pdf)
- Actors and licence of RAVDESS: [Zenodo record](https://zenodo.org/records/1188976)

The limits of 0.6 in test 4.5, 60% in test 4.7, 90% in tests 1.9, 2.2 and 4.8, and 40 ms in test 3.2 are choices and do not come from a study. The rows of the muscle table for anger and pain were checked against the sources above. The other rows are common knowledge about action units, and part 1 has to confirm them.
