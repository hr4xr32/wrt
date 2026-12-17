"""Read sanitized JPEG from stdin; return candidate masks in image coordinates."""
import json
import sys
import cv2
import numpy as np

cv2.setNumThreads(1)
frame = cv2.imdecode(np.frombuffer(sys.stdin.buffer.read(), np.uint8), cv2.IMREAD_GRAYSCALE)
cascade = cv2.CascadeClassifier('data/plates.xml')
regions = []
for left, top, width, height in cascade.detectMultiScale(frame, 1.08, 3, minSize=(42, 14)):
    regions.append([int(left), int(top), int(width), int(height)])
bright = cv2.threshold(frame, 174, 255, cv2.THRESH_BINARY)[1]
for contour in cv2.findContours(bright, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)[0]:
    left, top, width, height = cv2.boundingRect(contour)
    if height < 12 or not 2.8 < width / height < 6.2 or width > frame.shape[1] * .65:
        continue
    window = frame[top:top+height, left:left+width]
    transitions = (np.abs(np.diff(window.astype(np.int16), axis=1)) > 60).sum(axis=1)
    if (transitions >= 10).mean() > .18 and cv2.contourArea(contour) > width * height * .68:
        regions.append([left, top, width, height])
print(json.dumps(regions[:60]))
