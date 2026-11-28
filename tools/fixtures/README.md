# Fixtures of `tools/mock_ha.py`

`camera-1.jpg` … `camera-3.jpg` are the pictures the mock serves on the camera
routes, and what the tests of `src/camera.rs` decode. Each is 1920 x 1080 with:

- a white line, 8 px wide, on the outermost pixels (a crop at any edge shows);
- a 120 px block in each corner, 40 px from the edges: red (220, 30, 30) top
  left, green (30, 200, 30) top right, blue (30, 30, 220) bottom left, yellow
  (230, 220, 30) bottom right;
- as many white blocks in the middle as the picture's number, and two black
  diagonals;
- its own background: (20, 60, 120), (120, 60, 20) and (20, 110, 60).

They were drawn once with `gen_camera_frames.py`, which needs Pillow; neither
the host nor the build image has it, so it ran in a throwaway container:

    DOCKER_ARGS="--user 0:0" ./build.sh run sh -c 'apt-get -o Acquire::Check-Valid-Until=false update \
      && apt-get install -y --no-install-recommends python3-pil \
      && python3 tools/fixtures/gen_camera_frames.py tools/fixtures \
      && chown -R '"$(id -u):$(id -g)"' tools/fixtures'
