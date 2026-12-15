"""VRCLT clean-room YOLOX-Tiny experiment definition (Apache-2.0 Megvii YOLOX)."""

from pathlib import Path
from yolox.exp import Exp as BaseExp


TOOLS_DIR = Path(__file__).resolve().parent
DEFAULT_DATASET_DIR = TOOLS_DIR / "dataset"
DEFAULT_RUNS_DIR = TOOLS_DIR / "runs"


class Exp(BaseExp):
    def __init__(self):
        super().__init__()
        # Standard YOLOX-Tiny architecture
        self.depth = 0.33
        self.width = 0.375
        self.num_classes = 1
        self.exp_name = "vrclt_chatbox_yolox_tiny"
        self.output_dir = str(DEFAULT_RUNS_DIR)

        self.data_dir = str(DEFAULT_DATASET_DIR)
        self.train_ann = "instances_train_chatbox.json"
        self.val_ann = "instances_val_chatbox.json"
        self.data_num_workers = 0

        # WDDM-safe rectangular 16:9 training (scales 576x928 .. 704x1120)
        self.input_size = (640, 1024)
        self.test_size = (640, 1024)
        self.multiscale_range = 2

        self.mosaic_prob = 0.3
        self.enable_mixup = False
        self.mosaic_scale = (0.5, 1.5)
        self.translate = 0.05
        self.degrees = 0.0
        self.shear = 0.0
        self.flip_prob = 0.5
        self.hsv_prob = 1.0

        self.basic_lr_per_img = 0.01 / 16.0
        self.max_epoch = 10
        self.no_aug_epochs = 3
        self.warmup_epochs = 1
        self.eval_interval = 2
        self.seed = 42
        self.save_history_ckpt = False

        self.test_conf = 0.01
        self.nmsthre = 0.65

    def get_dataset(self, cache: bool = False, cache_type: str = "ram"):
        from yolox.data import COCODataset, TrainTransform

        return COCODataset(
            data_dir=self.data_dir,
            json_file=self.train_ann,
            name="",
            img_size=self.input_size,
            preproc=TrainTransform(
                max_labels=60,
                flip_prob=self.flip_prob,
                hsv_prob=self.hsv_prob,
            ),
            cache=cache,
            cache_type=cache_type,
        )

    def get_eval_dataset(self, **kwargs):
        from yolox.data import COCODataset, ValTransform

        return COCODataset(
            data_dir=self.data_dir,
            json_file=self.val_ann,
            name="",
            img_size=self.test_size,
            preproc=ValTransform(legacy=kwargs.get("legacy", False)),
        )
