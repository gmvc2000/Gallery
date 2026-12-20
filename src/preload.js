'use strict';

const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('galleryApi', {
  getConfig: () => ipcRenderer.invoke('gallery:getConfig'),
  getCount: () => ipcRenderer.invoke('gallery:getCount'),
  getPage: (offset, limit) => ipcRenderer.invoke('gallery:getPage', offset, limit),
  trashItem: (filePath) => ipcRenderer.invoke('gallery:trashItem', filePath),
  createSiblingEdit: (origPath) => ipcRenderer.invoke('gallery:createSiblingEdit', origPath),
  prepareLivePhoto: (stillPath, videoPath) =>
    ipcRenderer.invoke('gallery:prepareLivePhoto', stillPath, videoPath),
  benchEvent: (name) => ipcRenderer.invoke('gallery:benchEvent', name),
});
