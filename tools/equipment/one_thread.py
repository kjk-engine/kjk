"""One thread for numpy. A step has to load this before numpy.

With several threads numpy adds long sums up in pieces, and the last digit depends on how many there are. The simplifier in `light.py` then takes other
triangles away. The same files gave other light meshes that way when the step was started by hand and not by `rebuild.py`."""
import os

for _name in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS"):
    os.environ[_name] = "1"
