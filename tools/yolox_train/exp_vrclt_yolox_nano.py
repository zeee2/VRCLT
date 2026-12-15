"""VRCLT clean-room YOLOX-Nano experiment definition (ultra-lightweight Apache-2.0 Megvii YOLOX)."""

from pathlib import Path
import torch.nn as nn
from yolox.exp import Exp as BaseExp


TOOLS_DIR = Path(__file__).resolve().parent
DEFAULT_DATASET_DIR = TOOLS_DIR / "dataset"
DEFAULT_RUNS_DIR = TOOLS_DIR / "runs"


class Exp(BaseExp):
    def __init__(self):
        super().__init__()
        # Official Megvii YOLOX-Nano coefficients (depthwise separable convs, 0.91M params)
        self.depth = 0.33
        self.width = 0.25
        self.num_classes = 1
        self.exp_name = "vrclt_chatbox_yolox_nano"
        self.output_dir = str(DEFAULT_RUNS_DIR)

        self.data_dir = str(DEFAULT_DATASET_DIR)
        self.train_ann = "instances_train_chatbox.json"
        self.val_ann = "instances_val_chatbox.json"
        self.data_num_workers = 0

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
        self.max_epoch = 12
        self.no_aug_epochs = 4
        self.warmup_epochs = 1
        self.eval_interval = 3
        self.seed = 42
        self.save_history_ckpt = False

        self.test_conf = 0.01
        self.nmsthre = 0.65

    def get_model(self, sublinear=False):
        def init_yolo(M):
            for m in M.modules():
                if isinstance(m, nn.BatchNorm2d):
                    m.eps = 1e-3
                    m.momentum = 0.03

        if "model" not in self.__dict__:
            from yolox.models import YOLOX, YOLOPAFPN, YOLOXHead

            in_channels = [256, 512, 1024]
            backbone = YOLOPAFPN(
                self.depth,
                self.width,
                in_channels=in_channels,
                act=self.act,
                depthwise=True,
            )
            head = YOLOXHead(
                self.num_classes,
                self.width,
                in_channels=in_channels,
                act=self.act,
                depthwise=True,
            )
            self.model = YOLOX(backbone, head)

        self.model.apply(init_yolo)
        self.model.head.initialize_biases(1e-2)
        return self.model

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
