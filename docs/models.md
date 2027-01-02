# Models that find cats

kitty-cam comes with a small model, YOLOX-Nano. It can use another one, such as one that was trained on
pictures of your own cats, or a larger one that misses fewer.

## Use another model
Put the file where the service can read it, which is not in `/home`, and name it:

```nix
services.kitty-cam.model = "/var/lib/kittycam/model.onnx";
```

Without NixOS, that is `--model` or `KITTYCAM_MODEL` on `kittycam serve`. The file is read when the
service starts, so restart it after a change. The log then says `looking for cats with the model in`,
and what for. If the file cannot be used, the log says why, and the model that comes with kitty-cam
does everything.

With `catDetection = "all-day"`, your model only finds the visits, and the one that comes with
kitty-cam still draws the boxes, unless `liveBoxes` is off. So your model may be slow. It rests while
somebody watches, after each look for as long as that took. With `while-watched`, it draws the boxes.

## Try it first
`kittycam try` looks at a folder of [kept pictures](setup.md#keep-pictures-of-your-cats) as the
service would, and changes nothing. Run it on the server itself, to see how long a look takes there:

```
sudo kittycam try --model new.onnx /var/lib/kittycam/pictures
```

It says, for example:

```
Visit from 1798761602000-cat.jpg to 1798761655600-cat.jpg
Visits: 1
Pictures: 214, 131 of them with a cat on show
Time for a look: 45.2 ms, at most 61.0 ms
```

- Without `--model`, it tries the model that comes with kitty-cam, to compare with.
- A visit is what sends "Cat spotted": a cat on show without a break for at least 3 seconds and 6
  looks. It lasts until no cat has been on show for 10 minutes. The names are those of the first and
  the last picture with the cat.
- The time of a picture is in its name. After more than 5 seconds without one, it starts afresh, as
  nobody knows what was to be seen meanwhile. So the pictures kept every 5 minutes never make a visit.
- The pictures are scaled to the model's size just as the camera's are. Other files are skipped.
- The pictures are mostly those in which the model of that time saw something. What it missed
  altogether is hardly among them.

The service takes up to 5 pictures a second, and about 2 while nobody watches. A model that is slower
skips some. As a visit needs 6 looks, a model that takes 1 second for one finds a visit after about 6
seconds, and after about 12 while somebody watches. `kittycam try` does not slow down for that.

## What the file must hold
One ONNX file with its weights inside. Everything that is special to a model happens in the file, such
as another order of the colours, scaling, filling up, and turning its numbers into boxes.

| | |
|---|---|
| **In** | One picture, `uint8 [1, height, width, 3]`: rows from the top, and blue, green and red from 0 to 255 for each pixel. |
| **Out** | The first output, `float32 [1, N, 5]`: for each of N boxes its left, top, right and bottom edge, as shares of the picture from 0 to 1, and how likely it is a cat, from 0 to 1. |
| **Metadata** | `appears_at`, `appears_at_when_turned` and `stays_at`, each above 0 and at most 1. |

- The height and width are fixed in the file, and neither is more than 4096. kitty-cam scales the
  camera's pictures to that size, whatever theirs is. The video is 16:9, and is stretched to any other
  shape. A camera of another shape has black borders, as in the video.
- Boxes may be in any order, and the same cat may be there several times: of boxes that overlap by more
  than 45%, kitty-cam keeps the likeliest.
- A box appears at a score of `appears_at`, and stays while the cat scores `stays_at`, which is not
  above the other two. When kitty-cam looks at the picture upside down, a box appears at
  `appears_at_when_turned`.
- `tract` runs the model, on the processor. It does not know every kind of ONNX operation, and
  `kittycam try` says so if it does not.
